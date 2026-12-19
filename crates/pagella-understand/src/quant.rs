//! Simple symmetric int8/int4 weight quantization helpers for future model
//! runtimes. This module intentionally has no external dependencies.

use std::fmt;

/// Quantization/dequantization errors.
#[derive(Debug, Clone, PartialEq)]
pub enum QuantError {
    /// Input tensor is empty.
    EmptyTensor,
    /// Packed byte length does not match element count.
    InvalidPackedLength {
        /// Expected packed byte count.
        expected: usize,
        /// Actual packed byte count.
        actual: usize,
    },
    /// Scale is zero, negative, or non-finite.
    InvalidScale(f64),
}

impl fmt::Display for QuantError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTensor => formatter.write_str("cannot quantize an empty tensor"),
            Self::InvalidPackedLength { expected, actual } => write!(
                formatter,
                "packed int4 length {actual} does not match expected {expected}"
            ),
            Self::InvalidScale(scale) => write!(formatter, "invalid quantization scale {scale}"),
        }
    }
}

impl std::error::Error for QuantError {}

/// Symmetric int8-quantized tensor.
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedInt8 {
    /// Dequantization scale (`weight = value * scale`).
    pub scale: f64,
    /// Quantized signed 8-bit values.
    pub values: Vec<i8>,
}

/// Symmetric int4-quantized tensor packed two values per byte.
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedInt4 {
    /// Dequantization scale (`weight = value * scale`).
    pub scale: f64,
    /// Number of logical elements.
    pub len: usize,
    /// Packed nibbles: even indexes in the low nibble, odd in the high nibble.
    pub packed: Vec<u8>,
}

impl QuantizedInt8 {
    /// Dequantizes the tensor back to `f32` values.
    #[must_use]
    pub fn dequantize(&self) -> Vec<f32> {
        self.values
            .iter()
            .map(|&value| (f64::from(value) * self.scale) as f32)
            .collect()
    }
}

impl QuantizedInt4 {
    /// Dequantizes the tensor back to `f32` values.
    #[must_use]
    pub fn dequantize(&self) -> Vec<f32> {
        let mut output = Vec::with_capacity(self.len);
        for index in 0..self.len {
            let byte = self.packed[index / 2];
            let nibble = if index % 2 == 0 {
                byte & 0x0F
            } else {
                byte >> 4
            };
            let value = if nibble >= 8 {
                nibble as i8 - 16
            } else {
                nibble as i8
            };
            output.push((f64::from(value) * self.scale) as f32);
        }
        output
    }
}

fn max_abs(weights: &[f32]) -> Result<f32, QuantError> {
    if weights.is_empty() {
        return Err(QuantError::EmptyTensor);
    }
    let mut maximum = 0.0_f32;
    for &weight in weights {
        if weight.is_finite() {
            maximum = maximum.max(weight.abs());
        }
    }
    Ok(maximum)
}

/// Quantizes weights to symmetric int8 (`[-127, 127]`).
///
/// The scale is `max_abs / 127`; an all-zero tensor uses scale `0.0` and all
/// zero values. Non-finite weights are treated as zero.
pub fn quantize_int8(weights: &[f32]) -> Result<QuantizedInt8, QuantError> {
    let maximum = max_abs(weights)?;
    let scale = f64::from(maximum) / 127.0;
    let values = weights
        .iter()
        .map(|&weight| {
            if scale == 0.0 || !weight.is_finite() {
                0
            } else {
                (f64::from(weight) / scale).round().clamp(-127.0, 127.0) as i8
            }
        })
        .collect();
    Ok(QuantizedInt8 { scale, values })
}

/// Quantizes weights to symmetric int4 (`[-8, 7]`).
///
/// The scale is `max_abs / 7`; an all-zero tensor uses scale `0.0` and all
/// zero values. Non-finite weights are treated as zero. Odd element counts are
/// padded with a zero high nibble.
pub fn quantize_int4(weights: &[f32]) -> Result<QuantizedInt4, QuantError> {
    let maximum = max_abs(weights)?;
    let scale = f64::from(maximum) / 7.0;
    let mut packed = Vec::with_capacity(weights.len().div_ceil(2));
    let mut low_nibble: Option<u8> = None;
    for &weight in weights {
        let value = if scale == 0.0 || !weight.is_finite() {
            0.0
        } else {
            (f64::from(weight) / scale).round().clamp(-8.0, 7.0)
        };
        let nibble = (value as i8 as u8) & 0x0F;
        if let Some(low) = low_nibble.take() {
            packed.push(low | (nibble << 4));
        } else {
            low_nibble = Some(nibble);
        }
    }
    if let Some(low) = low_nibble {
        packed.push(low);
    }
    Ok(QuantizedInt4 {
        scale,
        len: weights.len(),
        packed,
    })
}

/// Dequantizes packed int4 data after validating its length.
pub fn dequantize_int4(data: &QuantizedInt4) -> Result<Vec<f32>, QuantError> {
    if !data.scale.is_finite() || data.scale < 0.0 {
        return Err(QuantError::InvalidScale(data.scale));
    }
    let expected = data.len.div_ceil(2);
    if data.packed.len() != expected {
        return Err(QuantError::InvalidPackedLength {
            expected,
            actual: data.packed.len(),
        });
    }
    Ok(data.dequantize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizes_and_dequantizes_int8_with_bounded_error() {
        let weights = [-1.0_f32, 0.0, 0.5, 1.0, -0.25];
        let quantized = quantize_int8(&weights).expect("quantize int8");
        assert!(quantized.scale > 0.0);
        assert_eq!(quantized.values[0], -127);
        assert_eq!(quantized.values[1], 0);
        let restored = quantized.dequantize();
        for (original, restored) in weights.iter().zip(restored) {
            assert!((original - restored).abs() <= quantized.scale as f32 * 0.5 + 1e-6);
        }
        assert!(matches!(quantize_int8(&[]), Err(QuantError::EmptyTensor)));
        let zeros = quantize_int8(&[0.0, 0.0]).expect("zeros");
        assert_eq!(zeros.scale, 0.0);
        assert!(zeros.values.iter().all(|&value| value == 0));
    }

    #[test]
    fn packs_int4_nibbles_and_validates_packed_length() {
        let weights = [-1.0_f32, 0.0, 0.5];
        let quantized = quantize_int4(&weights).expect("quantize int4");
        assert_eq!(quantized.len, 3);
        assert_eq!(quantized.packed.len(), 2);
        let restored = dequantize_int4(&quantized).expect("dequantize int4");
        assert_eq!(restored.len(), 3);
        for (original, restored) in weights.iter().zip(restored) {
            assert!((original - restored).abs() <= quantized.scale as f32 * 1.2);
        }
        let mut broken = quantized.clone();
        broken.packed.pop();
        assert!(matches!(
            dequantize_int4(&broken),
            Err(QuantError::InvalidPackedLength { .. })
        ));
        let invalid_scale = QuantizedInt4 {
            scale: -1.0,
            len: 1,
            packed: vec![0],
        };
        assert!(matches!(
            dequantize_int4(&invalid_scale),
            Err(QuantError::InvalidScale(_))
        ));
        let zeros = quantize_int4(&[0.0]).expect("zero int4");
        assert_eq!(zeros.scale, 0.0);
        assert_eq!(zeros.dequantize(), vec![0.0]);
    }
}
