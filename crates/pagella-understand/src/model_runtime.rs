//! Builds executable tensor graphs from GGUF weight files.

use std::fmt;

use crate::gguf::{
    GgufError, Q8_0MultiFile, read_gguf_f32_multi_with_metadata, read_gguf_q8_0_multi,
};
use crate::tensor::{GraphNode, ModelGraph, Tensor, TensorError};

/// Errors while building a graph from GGUF tensors.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelGraphError {
    /// GGUF decode error.
    Gguf(GgufError),
    /// Tensor construction error.
    Tensor(TensorError),
    /// Required weight or bias tensor was not found.
    MissingTensor(String),
    /// Weight shape was not two-dimensional or bias was not one-dimensional.
    InvalidTensorShape(String),
}

impl fmt::Display for ModelGraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gguf(error) => write!(formatter, "GGUF error: {error}"),
            Self::Tensor(error) => write!(formatter, "tensor error: {error}"),
            Self::MissingTensor(name) => write!(formatter, "missing tensor `{name}`"),
            Self::InvalidTensorShape(name) => {
                write!(formatter, "invalid shape for tensor `{name}`")
            }
        }
    }
}

impl std::error::Error for ModelGraphError {}

/// A named, decoded F32 tensor used to assemble a graph.
#[derive(Debug, Clone, PartialEq)]
struct NamedTensor {
    name: String,
    dims: Vec<usize>,
    data: Vec<f32>,
}

fn find<'a>(tensors: &'a [NamedTensor], name: &str) -> Result<&'a NamedTensor, ModelGraphError> {
    tensors
        .iter()
        .find(|tensor| tensor.name == name)
        .ok_or_else(|| ModelGraphError::MissingTensor(name.to_owned()))
}

fn as_tensor(tensor: &NamedTensor) -> Result<Tensor, ModelGraphError> {
    Tensor::new(tensor.dims.clone(), tensor.data.clone()).map_err(ModelGraphError::Tensor)
}

/// Builds a two-layer-per-block feed-forward graph from named tensors.
///
/// Tensors are named `layers.N.weight` and `layers.N.bias`. Hidden layers use
/// ReLU; the final layer is flattened and passed through softmax.
fn build_graph_from_tensors(
    tensors: &[NamedTensor],
    layers: usize,
) -> Result<ModelGraph, ModelGraphError> {
    if layers == 0 {
        return Err(ModelGraphError::MissingTensor("layers.0.weight".to_owned()));
    }
    let mut nodes = vec![GraphNode::Input(0)];
    let mut previous = 0usize;
    for layer in 0..layers {
        let weight_name = format!("layers.{layer}.weight");
        let bias_name = format!("layers.{layer}.bias");
        let weight = find(tensors, &weight_name)?;
        let bias = find(tensors, &bias_name)?;
        if weight.dims.len() != 2 || bias.dims.len() != 1 {
            return Err(ModelGraphError::InvalidTensorShape(weight_name));
        }
        let weight_index = nodes.len();
        nodes.push(GraphNode::Const(as_tensor(weight)?));
        let bias_index = nodes.len();
        nodes.push(GraphNode::Const(as_tensor(bias)?));
        let matmul_index = nodes.len();
        nodes.push(GraphNode::MatMul(previous, weight_index));
        let add_index = nodes.len();
        nodes.push(GraphNode::Add(matmul_index, bias_index));
        previous = add_index;
        if layer + 1 < layers {
            nodes.push(GraphNode::Relu(previous));
            previous = nodes.len() - 1;
        }
    }
    nodes.push(GraphNode::Flatten(previous));
    let softmax_index = nodes.len();
    nodes.push(GraphNode::Softmax(nodes.len() - 1));
    Ok(ModelGraph {
        nodes,
        outputs: vec![softmax_index],
    })
}

fn f32_named_tensors(
    file: &crate::gguf::GgufMultiFile,
) -> Result<Vec<NamedTensor>, ModelGraphError> {
    file.tensors
        .iter()
        .map(|tensor| {
            let dims = tensor
                .dims
                .iter()
                .map(|dimension| {
                    usize::try_from(*dimension)
                        .map_err(|_| ModelGraphError::InvalidTensorShape(tensor.name.clone()))
                })
                .collect::<Result<_, _>>()?;
            Ok(NamedTensor {
                name: tensor.name.clone(),
                dims,
                data: tensor.data.clone(),
            })
        })
        .collect()
}

/// Builds a feed-forward graph from an F32 multi-tensor GGUF file.
pub fn build_graph_from_gguf(bytes: &[u8], layers: usize) -> Result<ModelGraph, ModelGraphError> {
    let (file, _) = read_gguf_f32_multi_with_metadata(bytes).map_err(ModelGraphError::Gguf)?;
    build_graph_from_tensors(&f32_named_tensors(&file)?, layers)
}

/// Dequantizes a Q8_0 tensor into an F32 named tensor.
fn q8_0_named_tensor(
    tensor: &crate::gguf::GgufQuantTensor,
) -> Result<NamedTensor, ModelGraphError> {
    let dims = tensor
        .dims
        .iter()
        .map(|dimension| {
            usize::try_from(*dimension)
                .map_err(|_| ModelGraphError::InvalidTensorShape(tensor.name.clone()))
        })
        .collect::<Result<_, _>>()?;
    let scale = f64::from(tensor.scale);
    let data = tensor
        .data
        .iter()
        .map(|value| (f64::from(*value) * scale) as f32)
        .collect();
    Ok(NamedTensor {
        name: tensor.name.clone(),
        dims,
        data,
    })
}

/// Builds a feed-forward graph from a Q8_0 multi-tensor GGUF file.
///
/// Weights are dequantized with each tensor's F32 scale before graph assembly;
/// the resulting graph is identical in structure to the F32 variant.
pub fn build_graph_from_q8_0_gguf(
    bytes: &[u8],
    layers: usize,
) -> Result<ModelGraph, ModelGraphError> {
    let file: Q8_0MultiFile = read_gguf_q8_0_multi(bytes).map_err(ModelGraphError::Gguf)?;
    let tensors = file
        .tensors
        .iter()
        .map(q8_0_named_tensor)
        .collect::<Result<Vec<_>, _>>()?;
    build_graph_from_tensors(&tensors, layers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::{GgufQuantTensor, GgufTensor, write_gguf_f32_multi, write_gguf_q8_0_multi};
    use crate::tensor::execute_graph;

    fn weight_tensors() -> Vec<GgufTensor> {
        vec![
            GgufTensor {
                name: "layers.0.weight".to_owned(),
                dims: vec![2, 2],
                data: vec![1.0, 2.0, -1.0, 1.0],
            },
            GgufTensor {
                name: "layers.0.bias".to_owned(),
                dims: vec![2],
                data: vec![0.0, 1.0],
            },
            GgufTensor {
                name: "layers.1.weight".to_owned(),
                dims: vec![2, 2],
                data: vec![1.0, 0.0, 0.0, 1.0],
            },
            GgufTensor {
                name: "layers.1.bias".to_owned(),
                dims: vec![2],
                data: vec![0.0, 0.0],
            },
        ]
    }

    #[test]
    fn builds_and_executes_graph_from_gguf() {
        let tensors = weight_tensors();
        let bytes = write_gguf_f32_multi(&tensors).expect("write gguf");
        let graph = build_graph_from_gguf(&bytes, 2).expect("build graph");
        let input = Tensor::new(vec![1, 2], vec![2.0, 1.0]).expect("input");
        let outputs = execute_graph(&graph, &[input]).expect("execute");
        assert_eq!(outputs.len(), 1);
        assert_eq!(outputs[0].shape, vec![2]);
        assert!(outputs[0].data[1] > outputs[0].data[0]);
        assert!(build_graph_from_gguf(&bytes, 0).is_err());
    }

    #[test]
    fn builds_equivalent_graph_from_q8_0_gguf() {
        let scale = 0.5f32;
        let f32_tensors = weight_tensors();
        let q_tensors: Vec<GgufQuantTensor> = f32_tensors
            .iter()
            .map(|tensor| GgufQuantTensor {
                name: tensor.name.clone(),
                dims: tensor.dims.clone(),
                scale,
                data: tensor
                    .data
                    .iter()
                    .map(|value| (value / scale).round() as i8)
                    .collect(),
            })
            .collect();
        let bytes = write_gguf_q8_0_multi(&q_tensors).expect("write q8 gguf");
        let graph = build_graph_from_q8_0_gguf(&bytes, 2).expect("build q8 graph");
        let input = Tensor::new(vec![1, 2], vec![2.0, 1.0]).expect("input");
        let outputs = execute_graph(&graph, std::slice::from_ref(&input)).expect("execute q8");
        let f32_bytes = write_gguf_f32_multi(&f32_tensors).expect("write f32 gguf");
        let f32_graph = build_graph_from_gguf(&f32_bytes, 2).expect("build f32 graph");
        let f32_outputs = execute_graph(&f32_graph, &[input]).expect("execute f32");
        assert_eq!(outputs[0].shape, f32_outputs[0].shape);
        for (actual, expected) in outputs[0].data.iter().zip(&f32_outputs[0].data) {
            assert!((actual - expected).abs() < 0.01, "{actual} vs {expected}");
        }
        assert!(build_graph_from_q8_0_gguf(b"bad", 2).is_err());
    }
}
