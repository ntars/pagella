//! Minimal pure-Rust dense tensor primitives for a future model runtime.

use std::fmt;

/// Tensor construction and operation errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TensorError {
    /// Shape dimensions overflow or contain a zero-length dimension.
    InvalidShape,
    /// Data length does not match the shape product.
    DataLengthMismatch {
        /// Expected element count.
        expected: usize,
        /// Actual element count.
        actual: usize,
    },
    /// Node index does not reference an evaluated value.
    InvalidNodeIndex(usize),
    /// Matrix operands have incompatible shapes.
    ShapeMismatch {
        /// Left operand shape.
        left: Vec<usize>,
        /// Right operand shape.
        right: Vec<usize>,
    },
}

impl fmt::Display for TensorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidShape => {
                formatter.write_str("tensor shape must contain positive dimensions")
            }
            Self::DataLengthMismatch { expected, actual } => write!(
                formatter,
                "tensor data length {actual} does not match expected {expected}"
            ),
            Self::InvalidNodeIndex(index) => {
                write!(formatter, "invalid graph node index {index}")
            }
            Self::ShapeMismatch { left, right } => {
                write!(formatter, "tensor shape mismatch: {left:?} vs {right:?}")
            }
        }
    }
}

impl std::error::Error for TensorError {}

/// Dense row-major `f32` tensor.
#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    /// Dimension sizes (all positive).
    pub shape: Vec<usize>,
    /// Row-major values.
    pub data: Vec<f32>,
}

fn checked_len(shape: &[usize]) -> Result<usize, TensorError> {
    if shape.is_empty() || shape.contains(&0) {
        return Err(TensorError::InvalidShape);
    }
    shape
        .iter()
        .try_fold(1usize, |product, &dimension| product.checked_mul(dimension))
        .ok_or(TensorError::InvalidShape)
}

impl Tensor {
    /// Builds a tensor and validates its shape/data length.
    pub fn new(shape: Vec<usize>, data: Vec<f32>) -> Result<Self, TensorError> {
        let expected = checked_len(&shape)?;
        if data.len() != expected {
            return Err(TensorError::DataLengthMismatch {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self { shape, data })
    }

    /// Builds a zero-filled tensor.
    pub fn zeros(shape: Vec<usize>) -> Result<Self, TensorError> {
        let len = checked_len(&shape)?;
        Ok(Self {
            shape,
            data: vec![0.0; len],
        })
    }

    /// Element count implied by the shape.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Returns whether data is empty (never true for a valid tensor).
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Applies ReLU element-wise.
    #[must_use]
    pub fn relu(&self) -> Self {
        Self {
            shape: self.shape.clone(),
            data: self.data.iter().map(|&value| value.max(0.0)).collect(),
        }
    }

    /// Applies the logistic sigmoid element-wise.
    #[must_use]
    pub fn sigmoid(&self) -> Self {
        Self {
            shape: self.shape.clone(),
            data: self
                .data
                .iter()
                .map(|&value| 1.0 / (1.0 + (-value).exp()))
                .collect(),
        }
    }

    /// Returns the index of the maximum value using total ordering.
    #[must_use]
    pub fn argmax(&self) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (index, &value) in self.data.iter().enumerate() {
            if best.is_none_or(|(_, best_value)| value.total_cmp(&best_value).is_gt()) {
                best = Some((index, value));
            }
        }
        best.map(|(index, _)| index)
    }
}

/// Multiplies two 2-D row-major matrices.
pub fn matmul_2d(left: &Tensor, right: &Tensor) -> Result<Tensor, TensorError> {
    if left.shape.len() != 2 || right.shape.len() != 2 {
        return Err(TensorError::ShapeMismatch {
            left: left.shape.clone(),
            right: right.shape.clone(),
        });
    }
    let (rows, inner) = (left.shape[0], left.shape[1]);
    let (right_inner, columns) = (right.shape[0], right.shape[1]);
    if inner != right_inner {
        return Err(TensorError::ShapeMismatch {
            left: left.shape.clone(),
            right: right.shape.clone(),
        });
    }
    let mut data = vec![0.0_f32; rows * columns];
    for row in 0..rows {
        for column in 0..columns {
            let mut sum = 0.0_f32;
            for index in 0..inner {
                sum += left.data[row * inner + index] * right.data[index * columns + column];
            }
            data[row * columns + column] = sum;
        }
    }
    Tensor::new(vec![rows, columns], data)
}

/// Computes a numerically stable softmax over a 1-D tensor.
pub fn softmax_1d(tensor: &Tensor) -> Result<Vec<f32>, TensorError> {
    if tensor.shape.len() != 1 {
        return Err(TensorError::ShapeMismatch {
            left: tensor.shape.clone(),
            right: vec![tensor.len()],
        });
    }
    let maximum = tensor
        .data
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let exps: Vec<f32> = tensor
        .data
        .iter()
        .map(|&value| (value - maximum).exp())
        .collect();
    let sum: f32 = exps.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return Ok(vec![0.0; tensor.len()]);
    }
    Ok(exps.into_iter().map(|value| value / sum).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tensor_shapes_and_data_lengths() {
        let tensor = Tensor::new(vec![2, 2], vec![1.0, 2.0, 3.0, 4.0]).expect("tensor");
        assert_eq!(tensor.len(), 4);
        assert!(!tensor.is_empty());
        assert!(matches!(
            Tensor::new(vec![2, 2], vec![1.0]),
            Err(TensorError::DataLengthMismatch { .. })
        ));
        assert!(matches!(
            Tensor::new(vec![0, 2], Vec::new()),
            Err(TensorError::InvalidShape)
        ));
        assert!(matches!(
            Tensor::new(Vec::new(), Vec::new()),
            Err(TensorError::InvalidShape)
        ));
        assert_eq!(Tensor::zeros(vec![3]).expect("zeros").data, vec![0.0; 3]);
    }

    #[test]
    fn multiplies_matrices_and_applies_elementwise_ops() {
        let left = Tensor::new(vec![2, 2], vec![1.0, 2.0, 3.0, 4.0]).expect("left");
        let right = Tensor::new(vec![2, 2], vec![5.0, 6.0, 7.0, 8.0]).expect("right");
        let product = matmul_2d(&left, &right).expect("matmul");
        assert_eq!(product.data, vec![19.0, 22.0, 43.0, 50.0]);
        assert_eq!(product.shape, vec![2, 2]);
        let mixed = Tensor::new(vec![4], vec![-1.0, 0.0, 2.0, -0.5]).expect("mixed");
        assert_eq!(mixed.relu().data, vec![0.0, 0.0, 2.0, 0.0]);
        assert_eq!(mixed.argmax(), Some(2));
        assert!(matches!(
            matmul_2d(
                &left,
                &Tensor::new(vec![3, 2], vec![1.0; 6]).expect("other")
            ),
            Err(TensorError::ShapeMismatch { .. })
        ));
    }

    #[test]
    fn sigmoid_and_broadcast_multiply_work() {
        let values = Tensor::new(vec![4], vec![0.0, 1.0, -1.0, 100.0]).expect("values");
        let activated = values.sigmoid();
        assert!((activated.data[0] - 0.5).abs() < 1e-6);
        assert!(activated.data[1] > 0.7 && activated.data[1] < 0.8);
        assert!(activated.data[2] > 0.2 && activated.data[2] < 0.3);
        assert!(activated.data[3] > 0.99);
        assert_eq!(activated.shape, values.shape);
        let matrix = Tensor::new(vec![2, 2], vec![1.0, 2.0, 3.0, 4.0]).expect("matrix");
        let factors = Tensor::new(vec![2], vec![0.5, 2.0]).expect("factors");
        let scaled = mul_broadcast_2d(&matrix, &factors).expect("mul");
        assert_eq!(scaled.data, vec![0.5, 4.0, 1.5, 8.0]);
        assert!(
            mul_broadcast_2d(&matrix, &Tensor::new(vec![3], vec![1.0; 3]).expect("bad")).is_err()
        );
    }

    #[test]
    fn executes_mul_and_sigmoid_graph_nodes() {
        let graph = ModelGraph {
            nodes: vec![
                GraphNode::Input(0),
                GraphNode::Const(Tensor::new(vec![2], vec![0.5, 2.0]).expect("factors")),
                GraphNode::Mul(0, 1),
                GraphNode::Sigmoid(2),
            ],
            outputs: vec![3],
        };
        let input = Tensor::new(vec![1, 2], vec![1.0, 1.0]).expect("input");
        let outputs = execute_graph(&graph, &[input]).expect("execute");
        assert!((outputs[0].data[0] - 0.6224593).abs() < 1e-5);
        assert!((outputs[0].data[1] - 0.8807971).abs() < 1e-5);
        let bad = ModelGraph {
            nodes: vec![GraphNode::Sigmoid(9)],
            outputs: vec![0],
        };
        assert!(execute_graph(&bad, &[]).is_err());
    }

    #[test]
    fn softmax_is_normalized_and_handles_non_vector_input() {
        let logits = Tensor::new(vec![3], vec![1.0, 2.0, 3.0]).expect("logits");
        let probabilities = softmax_1d(&logits).expect("softmax");
        assert_eq!(probabilities.len(), 3);
        let sum: f32 = probabilities.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6);
        assert!(probabilities[2] > probabilities[1]);
        assert!(matches!(
            softmax_1d(&Tensor::new(vec![2, 1], vec![1.0, 2.0]).expect("matrix")),
            Err(TensorError::ShapeMismatch { .. })
        ));
        assert_eq!(
            softmax_1d(&Tensor::zeros(vec![1]).expect("zero")).expect("zero"),
            vec![1.0]
        );
    }
}

fn add_broadcast_2d(left: &Tensor, right: &Tensor) -> Result<Tensor, TensorError> {
    if left.shape.len() != 2 || right.shape.len() != 1 || right.shape[0] != left.shape[1] {
        return Err(TensorError::ShapeMismatch {
            left: left.shape.clone(),
            right: right.shape.clone(),
        });
    }
    let mut data = Vec::with_capacity(left.data.len());
    for row in left.data.chunks(left.shape[1]) {
        for (value, bias) in row.iter().zip(&right.data) {
            data.push(value + bias);
        }
    }
    Tensor::new(left.shape.clone(), data)
}

/// Element-wise multiplies a 2-D tensor by a 1-D factor vector.
pub fn mul_broadcast_2d(left: &Tensor, right: &Tensor) -> Result<Tensor, TensorError> {
    if left.shape.len() != 2 || right.shape.len() != 1 || right.shape[0] != left.shape[1] {
        return Err(TensorError::ShapeMismatch {
            left: left.shape.clone(),
            right: right.shape.clone(),
        });
    }
    let mut data = Vec::with_capacity(left.data.len());
    for row in left.data.chunks(left.shape[1]) {
        for (value, factor) in row.iter().zip(&right.data) {
            data.push(value * factor);
        }
    }
    Tensor::new(left.shape.clone(), data)
}

/// One operation in a small feed-forward tensor graph.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphNode {
    /// Input tensor at `index`.
    Input(usize),
    /// Constant tensor.
    Const(Tensor),
    /// Matrix multiplication of two earlier node outputs.
    MatMul(usize, usize),
    /// Element-wise addition with 1-D bias broadcasting.
    Add(usize, usize),
    /// Element-wise multiplication with 1-D factor broadcasting.
    Mul(usize, usize),
    /// Element-wise ReLU of an earlier node output.
    Relu(usize),
    /// Logistic sigmoid of an earlier node output.
    Sigmoid(usize),
    /// Flattens an earlier node output to a 1-D tensor.
    Flatten(usize),
    /// Softmax over a 1-D earlier node output.
    Softmax(usize),
}

/// A small feed-forward graph used to exercise a model runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelGraph {
    /// Nodes in evaluation order.
    pub nodes: Vec<GraphNode>,
    /// Indexes of returned output nodes.
    pub outputs: Vec<usize>,
}

/// Executes a [`ModelGraph`] and returns the selected output tensors.
pub fn execute_graph(graph: &ModelGraph, inputs: &[Tensor]) -> Result<Vec<Tensor>, TensorError> {
    let mut values: Vec<Tensor> = Vec::with_capacity(graph.nodes.len());
    for node in &graph.nodes {
        let value = match node {
            GraphNode::Input(index) => inputs
                .get(*index)
                .ok_or(TensorError::InvalidNodeIndex(*index))?
                .clone(),
            GraphNode::Const(tensor) => tensor.clone(),
            GraphNode::MatMul(left, right) => {
                let left_value = values
                    .get(*left)
                    .ok_or(TensorError::InvalidNodeIndex(*left))?;
                let right_value = values
                    .get(*right)
                    .ok_or(TensorError::InvalidNodeIndex(*right))?;
                matmul_2d(left_value, right_value)?
            }
            GraphNode::Add(left, right) => {
                let left_value = values
                    .get(*left)
                    .ok_or(TensorError::InvalidNodeIndex(*left))?;
                let right_value = values
                    .get(*right)
                    .ok_or(TensorError::InvalidNodeIndex(*right))?;
                add_broadcast_2d(left_value, right_value)?
            }
            GraphNode::Mul(left, right) => {
                let left_value = values
                    .get(*left)
                    .ok_or(TensorError::InvalidNodeIndex(*left))?;
                let right_value = values
                    .get(*right)
                    .ok_or(TensorError::InvalidNodeIndex(*right))?;
                mul_broadcast_2d(left_value, right_value)?
            }
            GraphNode::Relu(index) => values
                .get(*index)
                .ok_or(TensorError::InvalidNodeIndex(*index))?
                .relu(),
            GraphNode::Sigmoid(index) => values
                .get(*index)
                .ok_or(TensorError::InvalidNodeIndex(*index))?
                .sigmoid(),
            GraphNode::Flatten(index) => {
                let value = values
                    .get(*index)
                    .ok_or(TensorError::InvalidNodeIndex(*index))?;
                Tensor::new(vec![value.len()], value.data.clone())?
            }
            GraphNode::Softmax(index) => {
                let value = values
                    .get(*index)
                    .ok_or(TensorError::InvalidNodeIndex(*index))?;
                Tensor::new(value.shape.clone(), softmax_1d(value)?)?
            }
        };
        values.push(value);
    }
    graph
        .outputs
        .iter()
        .map(|index| {
            values
                .get(*index)
                .cloned()
                .ok_or(TensorError::InvalidNodeIndex(*index))
        })
        .collect()
}

#[cfg(test)]
mod graph_tests {
    use super::*;

    #[test]
    fn executes_two_layer_feed_forward_graph() {
        let graph = ModelGraph {
            nodes: vec![
                GraphNode::Input(0),
                GraphNode::Const(
                    Tensor::new(vec![2, 2], vec![1.0, 2.0, -1.0, 1.0]).expect("weights"),
                ),
                GraphNode::MatMul(0, 1),
                GraphNode::Relu(2),
                GraphNode::Flatten(3),
                GraphNode::Softmax(4),
            ],
            outputs: vec![3, 5],
        };
        let input = Tensor::new(vec![1, 2], vec![2.0, 1.0]).expect("input");
        let outputs = execute_graph(&graph, &[input]).expect("execute");
        assert_eq!(outputs[0].data, vec![1.0, 5.0]);
        let softmax = &outputs[1].data;
        assert_eq!(softmax.len(), 2);
        assert!((softmax[0] + softmax[1] - 1.0).abs() < 1e-6);
        assert!(softmax[1] > softmax[0]);
    }

    #[test]
    fn rejects_bad_node_references_and_shapes() {
        let graph = ModelGraph {
            nodes: vec![GraphNode::Input(3)],
            outputs: vec![0],
        };
        assert!(matches!(
            execute_graph(&graph, &[]),
            Err(TensorError::InvalidNodeIndex(3))
        ));
        let bad = ModelGraph {
            nodes: vec![
                GraphNode::Input(0),
                GraphNode::Const(Tensor::new(vec![2, 2], vec![1.0; 4]).expect("const")),
                GraphNode::MatMul(0, 1),
            ],
            outputs: vec![2],
        };
        let wrong = Tensor::new(vec![1, 3], vec![1.0; 3]).expect("wrong shape");
        assert!(matches!(
            execute_graph(&bad, &[wrong]),
            Err(TensorError::ShapeMismatch { .. })
        ));
    }
}
