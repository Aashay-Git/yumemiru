# Helping with YumeMiru

Bug reports and ideas are welcome, and so are changes to the code. For anything larger than a small fix, please open an
issue first, so nobody works for nothing.

## Building

You need Windows and [Rust](https://rustup.rs) with the C++ build tools it asks for.

```powershell
.\build.ps1          # builds YumeMiru.exe into this folder
.\build.ps1 -Test    # runs the tests, which need no game and no models
.\Setup.cmd          # fetches the engine and the models, to run it for real
```

A program that you built with `cargo` alone, in `target\release` or `target\debug`, uses `runtime`, `models` and `data` of this folder. Anywhere else, YumeMiru only uses what's next to it.

If you downloaded the code as a zip, Windows may refuse to run the script. `powershell -ExecutionPolicy Bypass -File build.ps1` runs it anyway.

## How the parts fit together

A picture of the game's window goes through these steps, all on your PC:

1. **Capture** (`capture.rs`): Windows hands over pictures of that one window. The game itself is never touched.
2. **When to read** (`change.rs`, `eyes.rs`): the screen is read once it has stopped changing, so half-typed lines aren't translated.
3. **Reading** (`reader`): meikiocr finds the lines. meikiocr and PP-OCRv5 both read them, and their answers are put together letter by letter. What's still in doubt goes to the careful reader, a small vision model.
4. **Layout** (`layout.rs`): lines become paragraphs, names, menus or columns.
5. **Translating** (`brain.rs`, `prompt.rs`): a language model in llama.cpp's `llama-server` gets the line, the lines before it, and the names in it. Lines seen before come from the saved ones.
6. **Drawing** (`paint.rs`, `overlay.rs`): the Japanese is painted over with its surroundings, and the English is drawn in the same colours, in a window that lets every click through.

| Folder | What's in it |
|---|---|
| `crates/core` | Everything that doesn't need Windows: text, layout, change detection, erasing, names, prompts, saved translations |
| `crates/reader` | Finding and reading text with ONNX Runtime |
| `crates/app` | The program: capture, overlay, tray icon, settings window, and starting the engines |
| `setup` | The setup script, and `parts.json`, the list of what it fetches |

In `crates/app/src`, good places to start are `main.rs` (which window is the game, keys, what a changed setting does),
`eyes.rs` (the loop that watches the screen), `brain.rs` (what is translated when) and `keeper.rs` (loading and unloading
the engines). Every setting is one entry in `DEFS` in `settings.rs`; the file, the checks and the window come from it.

## Trying things out without a game

```powershell
.\YumeMiru.exe --image page.bmp --out result.bmp                      # one picture, or a folder of them (BMP)
.\YumeMiru.exe --record play.ymrec                                    # records what YumeMiru sees while you play
.\YumeMiru.exe --replay play.ymrec --out frames --game test           # plays that back, and saves what you would have seen
.\YumeMiru.exe --window "part of a title"                             # translates any window
cargo run --release -p yumemiru-reader --example read -- runtime\ocr page.bmp   # only the reading
```

`--image`, `--replay` and `--records` also write the texts to `data\log.txt` and, without a lock, to `data\journal`. Pictures have to be BMP files with 24 or 32 bits, which Paint can save. Recordings and logs can hold what you played, so look at them before you share them.

## What matters here

- **Offline.** The program only ever talks to its own engine at 127.0.0.1 (`local.rs`). No update checks, no statistics, and no library that brings network code. Only the setup goes online.
- **The game is never touched.** No code in its process, no changed files. The one exception is Locale Emulator, for old games that need a Japanese PC, and only where the player switches it on.
- **The translator translates.** It doesn't judge, soften or leave out.
- **Light.** Every new dependency has to be worth its weight.
- **Plain words.** Texts in the window are short and free of jargon. Comments say why, not what.
- A change comes with a test where that's possible. `cargo fmt` and `cargo clippy` have no complaints.
- A change to reading, timing or erasing affects every game. Try it on more than one kind of picture, and say on which.
- After changing a dependency: `python tools/licences.py`. It writes the list of licences.
- For a release: raise the version in `Cargo.toml` and add to the changelog. `tools\release.ps1` packs the zip and its checksum.
- No text, pictures or names from real games in the code or the tests. Made-up ones do as well.
