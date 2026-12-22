# any-tts patches

Verbatim `any-tts 0.2.0` from crates.io (crate checksum a0db17af7a58bf8baf83d00e3d37cb862ba952bc623ca178b7706fee8df64fe3), files `src/`, `Cargo.toml`, `README.md`.
Used through `[patch.crates-io]` in the root `Cargo.toml`; excluded from the workspace.
This applies all four clone-hook changes in `docs/VOICE_CLONE_PLAN.md` §7.3, the Base-checkpoint shape handling required to load 0.6B, and non-panicking error handling in the touched model paths. Every changed source hunk is listed below.

## Changes

Line references use the patched files; paths are relative to this directory.

1. **Talker prompt hook (§7.3.1), `src/models/qwen3_tts/talker.rs`:**
   - Lines 31 and 41: optional borrowed trailing-pad tensor, disabled by default.
   - Lines 52–72: `with_pad_after_trailing` and alignment selection. Use pad `[1,1,H]` after trailing `[1,len,H]` is exhausted; without the hook, repeat the final trailing row as before.
   - Line 81: document the corrected text projection widths.
   - Lines 136 and 140: load the text projection as `text_hidden_size → text_hidden_size → hidden_size`. This matches the 0.6B Base checkpoint (`2048 → 2048 → 1024`) and preserves 1.7B dimensions.
   - Lines 288–292: allow an empty trailing tensor only when the pad hook is set.
   - Line 333: remove the cached trailing length; alignment is selected by the hook.
   - Lines 376 and 430: use the selected trailing/pad row for the first and later generation steps.
   - Lines 479–488: recover a poisoned RNG lock and use an explicit clock fallback instead of panicking.
   - Tests beginning at lines 536 and 558 check Base projection matrix shapes, pad selection, and unchanged legacy alignment.
2. **Code predictor sampling and Base-width path (§7.3.2), `src/models/qwen3_tts/code_predictor.rs`:**
   - Lines 27 and 44–46: optional input projection and per-call temperature/top-k/top-p state. The 0.6B checkpoint omits `small_to_mtp_projection` when both widths are 1024; unequal widths keep the learned projection.
   - Lines 73–82: select identity only for matching widths, otherwise load the existing learned projection.
   - Lines 143–145: preserve current defaults `1.0`, `50`, `0.8`.
   - Lines 150–178: sampling setter, restore-on-return helper, and checked code-group embedding API for IDs `[1,len]` to hidden `[1,len,H]`.
   - Lines 218, 247, 264, and 273: use the optional projection and configured sampling controls.
   - Lines 293–299 and 314–328: identity/projection helper and sampling with greedy argmax for nonpositive temperatures.
   - Lines 335–345: recover a poisoned RNG lock and use an explicit clock fallback instead of panicking.
   - Lines 373–376 include focused tests from `src/models/qwen3_tts/code_predictor_tests.rs:1–88`, covering matching/different widths, defaults, overrides, restoration on success/error, sampling controls, and greedy prediction.
3. **Child module, public types, and fallible resource/lock handling (§7.3.3), `src/models/qwen3_tts/model.rs`:**
   - Lines 25–28 add `clone_hooks.rs` as a child module, document the public re-export, and re-export `CloneSpecialIds` and `CodeGenOptions`.
   - Lines 63–67 return `TtsError::FileMissing` for an absent config; lines 335–340 and 365–370 do the same for a missing tokenizer.
   - Lines 411–414 and 609–631 map poisoned talker/code-predictor locks to errors rather than panicking.
4. **Clone hook API (§7.3.4), `src/models/qwen3_tts/clone_hooks.rs:1–370` (new file):**
   expose model metadata, normalized language IDs, unchanged-template tokenization, compute-dtype hidden embeddings `[1,len,H]`, nine special IDs, generation from prefill `[1,P,H]`, trailing `[1,T,H]`, and pad `[H]` to frame-major codes `[frames,16]`, plus mono 24 kHz decoding. Validate group counts, tensor shapes, and options through `TtsError`; restore predictor sampling after success or error.

`PATCHES.md` is the complete source-patch inventory. No dependency or feature changes.
