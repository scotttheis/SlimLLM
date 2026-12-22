use super::*;

fn predictor() -> Result<CodePredictor> {
    let config: CodePredictorConfig = serde_json::from_str(
        r#"{
            "hidden_size":4,"num_hidden_layers":0,"num_attention_heads":1,
            "num_key_value_heads":1,"head_dim":4,"intermediate_size":8,
            "vocab_size":4,"num_code_groups":16
        }"#,
    )
    .map_err(|error| candle_core::Error::Msg(error.to_string()))?;
    CodePredictor::load(
        &config,
        4,
        VarBuilder::zeros(DType::F32, &Device::Cpu),
        &Device::Cpu,
        DType::F32,
    )
}

#[test]
fn code_predictor_omits_projection_when_hidden_sizes_match() -> Result<()> {
    let cp = predictor()?;
    assert!(cp.input_proj.is_none());
    Ok(())
}

#[test]
fn code_predictor_keeps_projection_when_hidden_sizes_differ() -> Result<()> {
    let config: CodePredictorConfig = serde_json::from_str(
        r#"{
            "hidden_size":2,"num_hidden_layers":0,"num_attention_heads":1,
            "num_key_value_heads":1,"head_dim":2,"intermediate_size":4,
            "vocab_size":4,"num_code_groups":16
        }"#,
    )
    .map_err(|error| candle_core::Error::Msg(error.to_string()))?;
    let cp = CodePredictor::load(
        &config,
        4,
        VarBuilder::zeros(DType::F32, &Device::Cpu),
        &Device::Cpu,
        DType::F32,
    )?;
    let projection = cp.input_proj.as_ref().ok_or_else(|| {
        candle_core::Error::Msg("different hidden sizes need a projection".into())
    })?;
    assert_eq!(projection.weight().dims(), [2, 4]);
    Ok(())
}

#[test]
fn clone_hook_sampling_restores_success_and_error() -> Result<()> {
    let mut cp = predictor()?;
    assert_eq!((cp.temperature, cp.top_k, cp.top_p), (1., 50, 0.8));
    cp.set_sampling(0.7, 3, 0.9);
    assert_eq!((cp.temperature, cp.top_k, cp.top_p), (0.7, 3, 0.9));
    cp.with_sampling(0., 1, 1., |active| {
        assert_eq!(
            (active.temperature, active.top_k, active.top_p),
            (0., 1, 1.)
        );
        Ok(())
    })?;
    assert_eq!((cp.temperature, cp.top_k, cp.top_p), (0.7, 3, 0.9));
    let failed: Result<()> = cp.with_sampling(0.2, 2, 0.5, |_| {
        candle_core::bail!("intentional generation failure")
    });
    assert!(failed.is_err());
    assert_eq!((cp.temperature, cp.top_k, cp.top_p), (0.7, 3, 0.9));
    Ok(())
}

#[test]
fn clone_hook_predictor_uses_sampling_controls() -> Result<()> {
    let mut cp = predictor()?;
    let hidden = Tensor::zeros((1, 4), DType::F32, &Device::Cpu)?;
    let embed = hidden.unsqueeze(1)?;
    cp.set_sampling(f64::NAN, 0, 1.);
    assert!(cp
        .predict_step_and_sum(&hidden, 0, &embed, &Device::Cpu)
        .is_err());
    cp.set_sampling(-1., 0, 1.);
    let (summed, codes) = cp.predict_step_and_sum(&hidden, 0, &embed, &Device::Cpu)?;
    assert_eq!(codes, [0; 15]);
    assert_eq!(summed.dims(), [1, 1, 4]);
    Ok(())
}
