//! SafeTensors loading and weight-norm folding for `[out, in, kernel]` weights.

use std::path::Path;

use candle_core::{DType, Device, Result as CandleResult, Tensor};
use candle_nn::VarBuilder;

use super::require_file;
use crate::error::AudioError;

/// Opens a converted checkpoint as an F32 variable builder without copying its mapped file.
pub(crate) fn open_safetensors(
    path: &Path,
    device: &Device,
) -> std::result::Result<VarBuilder<'static>, AudioError> {
    open_safetensors_with_dtype(path, device, DType::F32)
}

/// Opens weights with the requested compute dtype while preserving stored shapes such as
/// `[out, in]` linear matrices and `[out, in, kernel]` convolution kernels.
pub(crate) fn open_safetensors_with_dtype(
    path: &Path,
    device: &Device,
    dtype: DType,
) -> std::result::Result<VarBuilder<'static>, AudioError> {
    require_file(path)?;
    // SAFETY: model checkpoints are only read through this mapping. The loader never writes to
    // mapped data; Candle copies each requested tensor to its owned device storage.
    unsafe { VarBuilder::from_mmaped_safetensors(&[path.to_path_buf()], dtype, device) }
        .map_err(|error| super::engine_error("SafeTensors load", error))
}

/// Folds PyTorch weight normalization on `[out, in, kernel]` tensors along `dim`.
///
/// `weight_v` and `weight_g` are the stored direction and magnitude; the result has the same
/// shape as `weight_v` and is used directly by the convolution.
pub(crate) fn fold_weight_norm(
    weight_v: &Tensor,
    weight_g: &Tensor,
    dim: usize,
) -> CandleResult<Tensor> {
    let rank = weight_v.rank();
    if rank == 0 || dim >= rank || weight_g.rank() != rank {
        candle_core::bail!(
            "weight norm expects matching non-scalar ranks and a dimension inside the tensor"
        );
    }
    let mut norm = weight_v.sqr()?;
    for axis in (0..rank).rev() {
        if axis != dim {
            norm = norm.sum_keepdim(axis)?;
        }
    }
    weight_v
        .broadcast_mul(weight_g)?
        .broadcast_div(&norm.sqrt()?)
}

#[cfg(test)]
mod tests {
    use super::fold_weight_norm;
    use candle_core::{Device, Tensor};

    #[test]
    fn folds_convolution_weight_norm_per_output_channel() {
        let device = Device::Cpu;
        let direction = Tensor::from_vec(vec![3.0_f32, 4.0, 0.0, 2.0], (2, 2, 1), &device).unwrap();
        let magnitude = Tensor::from_vec(vec![10.0_f32, 6.0], (2, 1, 1), &device).unwrap();
        let weight = fold_weight_norm(&direction, &magnitude, 0).unwrap();
        assert_eq!(
            weight.flatten_all().unwrap().to_vec1::<f32>().unwrap(),
            [6.0, 8.0, 0.0, 6.0]
        );
    }
}
