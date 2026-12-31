Third-party notices

SlimLLM is released under the MIT License. It is built with the work of others, which keeps its own licences.

BUILT INTO THE PROGRAM

Rust libraries: open-source crates under permissive licences (mainly MIT, Apache-2.0 and Unicode-3.0, plus BSL-1.0 and Zlib for a few window-handling crates). The full list is in DEPENDENCIES.md in the source.

option-ext 0.2.0: Mozilla Public License 2.0. Source: https://crates.io/crates/option-ext/0.2.0

libloading: ISC License.

any-tts 0.2.0 (speech engine, with a small change of ours): MIT or Apache-2.0.

Fonts: Inter and JetBrains Mono (SIL Open Font License); the fonts bundled with egui (SIL Open Font License, Ubuntu Font Licence, MIT).

Spelling dictionary: SCOWL (en_US).

How words sound (for the avatar's mouth): CMU Pronouncing Dictionary, Copyright (C) 1993-2015 Carnegie Mellon University, BSD 2-Clause License.

What the sounds sound like (for the avatar's mouth): made by us from speech of Pocket TTS by Kyutai (CC BY 4.0), https://huggingface.co/kyutai/pocket-tts

The 3D character: SlimLLM reads character files by the published VRM and MToon specifications (VRM Consortium). Settings of older (0.x) files are translated the way three-vrm (MIT, pixiv Inc.) does. Its gestures, moods and motions are our own. The Windows download comes with one character, Kiana, made by the author of SlimLLM; she is not under the MIT licence. A character file keeps its own licence, stored in the file.

The licence texts for the fonts, both dictionaries and libloading are in the THIRD_PARTY folder of the download.

SHIPPED BESIDE THE PROGRAM (Windows)

cudart64_12.dll: NVIDIA CUDA runtime, under the CUDA Toolkit End User License Agreement.

vcruntime140.dll: Microsoft Visual C++ runtime, under the Visual Studio redistributable terms.

DOWNLOADED ONLY WHEN YOU ASK (not part of SlimLLM)

llama.cpp (chat engine): MIT.

stable-diffusion.cpp (picture engine): MIT.

Models and voices each have their own licence; check a model's page before using it. Some speech models (parts of IndexTTS-2, Voxtral) are for personal, non-commercial use only. Details are in THIRD_PARTY_MODELS.md.

Copying a real person's voice needs that person's consent.
