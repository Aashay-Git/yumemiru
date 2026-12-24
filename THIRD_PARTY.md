# What YumeMiru is built on

YumeMiru itself is under the [MIT licence](LICENSE). It couldn't exist without the work of the people below. Thank you.

## Fetched by the setup

None of these are in this repository or in the download of YumeMiru. The setup gets them from the pages of the people who
made or packed them, in exactly the versions listed in [setup/parts.json](setup/parts.json). Each has its own licence.

| Part | What it does | Licence |
|---|---|---|
| [llama.cpp](https://github.com/ggml-org/llama.cpp) (Vulkan build) | Runs the translator and the careful reader on the graphics card | MIT |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) by Microsoft | Runs the quick readers on the processor | MIT |
| [meiki text detector](https://huggingface.co/rtr46/meiki.text.detect.v0) by rtr46 | Finds where text is | LGPL-3.0 |
| [meiki text reader](https://huggingface.co/rtr46/meiki.txt.recognition.v0) by rtr46 | Quick reader, made for games | LGPL-3.0 |
| [PP-OCRv5 mobile](https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx) by PaddlePaddle | Second quick reader | Apache-2.0 |
| [PaddleOCR-VL for manga](https://huggingface.co/LunarOilRig/PaddleOCR-VL-manga-GGUF), packed by LunarOilRig | Careful reader for unusual lettering | Apache-2.0 |
| [Sugoi 14B Ultra](https://huggingface.co/mradermacher/Sugoi-14B-Ultra-HF-i1-GGUF), packed by mradermacher | Translator, best quality. Built on Qwen 2.5 14B | Apache-2.0 |
| [Hy-MT3 7B heresy](https://huggingface.co/kalle07/Hy-MT3-7B-heresy-ara-GGUF), packed by kalle07 | Translator, lighter. Built on Tencent's Hy-MT3 | Apache-2.0 |
| [Visual C++ Runtime](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) by Microsoft | Needed by the two at the top. Only fetched if Windows doesn't have it | Microsoft's own |

## Optional, added by hand

[Locale Emulator](https://github.com/xupefei/Locale-Emulator) (LGPL-3.0) starts old games as if on a Japanese PC. YumeMiru uses it when it's there.

## Built into YumeMiru.exe

Rust libraries, SQLite, and Rust's standard library. Their licences are in [licences/rust-crates.txt](licences/rust-crates.txt).

The way YumeMiru uses the meiki models, cutting out the lines and turning the models' answers into letters, follows
[meikiocr](https://github.com/rtr46/meikiocr) by rtr46, which is under the [Apache License 2.0](licences/Apache-2.0.txt).
