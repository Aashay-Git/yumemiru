# YumeMiru

**Play Japanese games in English, without internet.** YumeMiru watches the game's window, reads the Japanese, and draws the English in the same place, in the game's own colours.

![A scene from a visual novel, a menu and a notice board turning from Japanese into English](docs/pictures/yumemiru.gif)

- **Offline.** Reading and translating both happen on your PC. Once it's set up, nothing is sent anywhere, and it works with the network cable pulled out.
- **On the game itself.** Dialogue, menus, names, notes on a wall: no second window to look at, nothing to copy or paste.
- **Nothing to set up for each game.** Open YumeMiru, start your game, say yes once. If it doesn't ask, choose the game from the open windows. It looks at the picture, so it doesn't matter what the game was made with.

This is a beta made by one person. It works well enough to play with, and it still makes mistakes: see [what it can't do](#what-it-cant-do).

## What you need

| | |
|---|---|
| Windows | 10 (version 1903 or later) or 11, 64-bit |
| Graphics card | 8 GB of memory for the best translations, or 6 GB for the lighter translator. It also works with less, only slower |
| Memory | 16 GB |
| Disk | About 8 GB, or 13 GB with both translators. An SSD makes the start faster |
| Internet | Only for the setup |
| Japanese in Windows | Not needed for English. Only romaji and learning mode need it, and kanji names are read better with it: [how to add it](docs/guide.md#japanese-in-windows) |

So far it has been tested on one PC: a laptop with an NVIDIA RTX 4060 (8 GB), 16 GB of memory and Windows 11. There, a line of dialogue takes about a second. The lighter translator also ran on the AMD graphics chip inside its processor. Other AMD and Intel cards should work too, since the engine uses Vulkan, but nobody has tried yet. If you do, [please tell how it went](../../issues). Without a graphics card everything still works, but a line takes about 4 seconds.

## Setting it up

1. Download `YumeMiru-0.2.0.zip` from [Releases](../../releases) and unpack it into a folder of its own, for example `D:\YumeMiru`. Everything stays in that folder.
2. Open **Setup.cmd** in it. Windows may show it only as **Setup**: it's the file, not the folder. It asks which translator you want, then fetches the parts that aren't in the zip: about 1 GB, plus 4.6 GB for the lighter translator or 6.9 GB for the better one. If it's interrupted, open it again and it carries on. Every file is checked. If Windows lacks Microsoft's Visual C++ Runtime, Setup offers to install it, and Windows asks for your permission.
3. Open **YumeMiru.exe**, then your game. YumeMiru asks once whether to translate it. It only asks for games from Steam and those made with a well-known engine, and never for one with an anti-cheat. If it doesn't ask, open its window (click the small moon in the system tray, next to the clock), click **Add a game**, and choose the game from the open windows.

Windows may say **"Windows protected your PC"** at step 2 or 3, because neither file is signed: a certificate costs money every year. **More info**, then **Run anyway** opens it. If you'd rather not trust a stranger's program, that's sensible: all of the code is here, and you can [build it yourself](#building-it-yourself).

To remove YumeMiru, open **Uninstall.cmd** in its folder. It closes YumeMiru, takes it off the programs that start with Windows and out of the Start menu, and deletes it with everything the setup fetched, and Locale Emulator if you put it there. It asks whether your names, history and settings should go too. Files that aren't YumeMiru's stay.

### Which translator?

The translator is a language model, a large file that runs on your own graphics card. There are two, and the setup asks which you want. You can also [use one of your own](#your-own-model).

| | Best quality | Lighter |
|---|---|---|
| Model | Sugoi 14B Ultra | Hy-MT3 7B heresy |
| Download | 6.9 GB | 4.6 GB |
| Needs | A graphics card with 8 GB | A graphics card with 6 GB. With less, it runs on the graphics chip in the processor or on the processor itself. That's slower, and needs 5.5 GB of free ordinary memory |
| Good for | Visual novels, RPGs, most 2D games | Heavy 3D games, older PCs |
| English | The most natural | A little stiffer, now and then a wrong name |

**With 8 GB or more, take both** if you have the room. YumeMiru uses the better one, and changes to the lighter one by itself in a game that needs the graphics card. You can open the setup again later and add the other.

There are four smaller models as well, which only *read*. One finds the text, two quick ones read it and check each other, and a careful one looks again at fancy lettering. Everybody gets these, and there's nothing to choose.

#### Your own model

Do you have a stronger PC, or a model you like better? Any language model that llama.cpp can run works, as a `.gguf` file: choose it in YumeMiru's window under **Translation > Your own model**, for all games or only one. It then takes the place of the best translator. The setup has a choice for this too, so you don't have to fetch one of the two above.

- It can be larger than your graphics card. What doesn't fit there is done by the processor, which is slower. With several graphics cards, all of them are used.
- For a model in several files, choose the first one.
- It should know Japanese well. YumeMiru switches off "thinking" where the model allows it, because that takes too long in a game.
- YumeMiru was only tested with its own two. Another model may be worse, answer you instead of translating, or refuse some lines.

<details>
<summary><b>Doing it by hand, without the setup</b></summary>

Setup.cmd does nothing but fetch these files and put them where they belong. You can do the same. All folders are inside YumeMiru's own folder; make the ones that aren't there. The exact versions and checksums are in [setup/parts.json](setup/parts.json).

| Get | From | Put it in |
|---|---|---|
| `llama-b13543-bin-win-vulkan-x64.zip`, unpacked | [llama.cpp](https://github.com/ggml-org/llama.cpp/releases/tag/b13543) | `runtime\llama-vulkan\` (`llama-server.exe` directly in it) |
| `onnxruntime.dll` | [ONNX Runtime 1.32.0](https://pypi.org/project/onnxruntime/1.32.0/#files): take the file ending in `win_amd64.whl`, rename it to `.zip`, and look in `onnxruntime\capi` | `runtime\ocr\` |
| `meiki.text.detect.v0.1.960x544.onnx` | [meiki text detector](https://huggingface.co/rtr46/meiki.text.detect.v0/tree/main) | `runtime\ocr\meiki\` |
| `meiki.text.rec.v0.960x32.onnx` | [meiki text reader](https://huggingface.co/rtr46/meiki.txt.recognition.v0/tree/main) | `runtime\ocr\meiki\` |
| `inference.onnx` and `inference.yml` | [PP-OCRv5 mobile](https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/tree/main) | `runtime\ocr\ppocr\` |
| `PaddleOCR-VL-manga-Q4_K_M.gguf` and `mmproj-Q8_0.gguf` | [PaddleOCR-VL for manga](https://huggingface.co/LunarOilRig/PaddleOCR-VL-manga-GGUF/tree/main) | `runtime\ocr\paddle-vl-manga\` |
| `Sugoi-14B-Ultra-HF.i1-IQ3_M.gguf` (best quality) | [Sugoi 14B Ultra](https://huggingface.co/mradermacher/Sugoi-14B-Ultra-HF-i1-GGUF/tree/main) | `models\` |
| `Hy-MT3-7B-heresy-ara-Q4_K_M.gguf` (lighter) | [Hy-MT3 7B heresy](https://huggingface.co/kalle07/Hy-MT3-7B-heresy-ara-GGUF/tree/main) | `models\` |
| Visual C++ Runtime, if Windows doesn't have it yet | [Microsoft](https://aka.ms/vc14/vc_redist.x64.exe) | Open it, and it installs itself |

One translator is enough. Afterwards, `.\Setup.cmd -Check` says whether everything is there and undamaged. For the engine and ONNX Runtime it can't tell which version you put there. That's fine for playing, but Setup.cmd would fetch these two once more. Files you already have can be used too: `.\Setup.cmd -From "D:\Downloads"` takes them from that folder, and fetches only what isn't there or is damaged.

To type these commands, right click an empty place in YumeMiru's folder and choose **Open in Terminal**. On Windows 10, hold Shift while you right click, and choose **Open PowerShell window here**.

</details>

## Playing

When YumeMiru is open, a small moon sits in the system tray, next to the clock. (Windows may hide it behind the little arrow there.) You can close the window; YumeMiru waits there, and uses next to nothing until a game starts. The translator then needs about ten seconds to load, and is put away again when the game closes.

| Key | While the game is in front |
|---|---|
| Alt+1 | Read the screen again, more carefully |
| Alt+2 | Show or hide the English |
| Alt+3 | Pause, and free the graphics card |
| Alt+4 | Earlier lines |
| Alt+5 | Copy the last line, Japanese and English |
| Alt+6 | Show or hide the romaji: the Japanese in our letters, like "Kyou wa ame da" |

All keys can be changed. Is a name wrong? Open YumeMiru's window, choose **Names**, and click it: the game uses the new one straight away.

## What it can do

| In the game | With YumeMiru |
|---|---|
| ![A menu in Japanese](docs/pictures/menu-before.jpg) | ![The same menu in English](docs/pictures/menu-after.jpg) |
| ![A chat on a phone in Japanese](docs/pictures/phone-before.jpg) | ![The same chat in English](docs/pictures/phone-after.jpg) |
| ![Two lines with coloured words](docs/pictures/colours-before.jpg) | ![The same words have the same colours in English](docs/pictures/colours-after.jpg) |
| ![Three notes pinned to a board at an angle](docs/pictures/board-before.jpg) | ![The notes in English, at the same angle](docs/pictures/board-after.jpg) |

These scenes were drawn for this page. The English in them is what YumeMiru really made of them. [More scenes](docs/guide.md#more-scenes) are in the guide. In the moving picture at the top, the story runs at its real speed; a new menu takes a few seconds, and is there at once the next time.

- **It fits in.** The English takes the size, colour and angle of the Japanese, and a coloured word usually keeps its colour. Or choose your own font, colours, or a plain dark box.
- **It remembers.** The translator sees the lines before, and names stay the same. A line you've seen before is there at once.
- **[Learning Japanese](docs/guide.md#learning-japanese):** keep the Japanese, with its reading and the English above it.
- **[History](docs/guide.md#what-is-kept-on-your-pc):** read, search and correct every line you've seen.
- **[Reading ahead](docs/guide.md#reading-ahead):** in some games the next line can be translated before you click.
- **[Every game its own settings](docs/guide.md#settings)**, in a library with covers.
- **[Old games](docs/guide.md#old-games-that-show-nonsense)** that show nonsense on a Windows that isn't Japanese can be started in Japanese locale.
- **[Hidden games](docs/guide.md#hidden-games):** games you'd rather keep to yourself go on a page behind a PIN.
- The translation is uncensored: nothing is softened or left out on purpose.

![YumeMiru's window with a library of games](docs/pictures/window.png)

**[The guide](docs/guide.md)** explains all of it.

## What it can't do

- **It isn't a human translator.** Most lines read well. Some are wrong, above all when the Japanese doesn't say who is meant, or for puns and rare names.
- It only reads what's on the screen. There's a short wait after each line, about a second on a good card.
- It only translates from Japanese, and only into English.
- Single words written only in kana, like the items in old games, are sometimes plainly wrong. YumeMiru knows the most usual ones; you can add others under **Names**.
- Curved text, handwriting, and letters that are half covered are often misread. Drawings are sometimes taken for words.
- On Windows 10, Windows itself draws a thin yellow frame around the game while YumeMiru looks at it.
- Voices and videos without subtitles stay as they are.
- A few games take over the whole screen for themselves ("exclusive fullscreen"), and the English may not show on top of them. Windowed or borderless is the safe choice.

## Questions

**Can I be banned for it?** YumeMiru looks at the window like a screen recorder does, and draws a see-through window on top. It changes none of the game's files and doesn't play for you. After one of its Alt keys it sends Windows a single key press that does nothing, so that the game's menu bar doesn't open. Two things go further, and both are off until you switch them on: **Read ahead** reads the game's files, and **Start in Japanese locale** goes into the running game. YumeMiru doesn't use them where it finds an anti-cheat. Still, nobody can promise what an anti-cheat makes of that. It's made for games you play alone, and I'd leave it off in competitive online games.

**Where does my text go?** Nowhere. The only network connection is between YumeMiru and its own engine, inside your PC (127.0.0.1). There are no statistics and no check for updates. What it keeps is in its `data` folder. History, saved translations and detailed records are locked to your Windows account. Settings, names and your notes about a game are normal text files.

**It's slow.** Look at **Advanced** in the window to see what's running where. Close other programs that use the graphics card, or choose **Always lighter** under **Translation > Translator**. That needs the lighter translator; Setup.cmd fetches it if you don't have it yet.

**Nothing happens in my game.** Is the game in the library? If not, click **Add a game** and choose it from the open windows. Is **Translate this game** on? Press Alt+1. If the game runs in fullscreen, try windowed or borderless.

**It says something is missing.** Open Setup.cmd again. It only fetches what isn't there or has changed.

**Something else is wrong.** [Open an issue](../../issues/new/choose). A picture of the game with and without the English (Alt+2) helps the most.

## Building it yourself

With [Rust](https://rustup.rs) installed, `.\build.ps1` makes `YumeMiru.exe`, and `.\Setup.cmd` fetches the rest. [CONTRIBUTING.md](CONTRIBUTING.md) explains how it works inside.

## Licence and thanks

YumeMiru is free and open source under the [MIT licence](LICENSE). The engine and the models belong to the people who made them, and come with licences of their own: [THIRD_PARTY.md](THIRD_PARTY.md) names them all. Please buy the games you play.

I made this with a lot of help from an AI (Claude), which wrote most of the code.
