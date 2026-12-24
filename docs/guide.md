# The guide to YumeMiru

How to set it up is in the [README](../README.md). This page explains everything else, and you don't need to read it to play.

- [More scenes](#more-scenes)
- [The library](#the-library)
- [Settings](#settings)
- [Keys](#keys)
- [Names](#names)
- [Heavy 3D games](#heavy-3d-games)
- [Learning Japanese](#learning-japanese)
- [Japanese in Windows](#japanese-in-windows)
- [Reading ahead](#reading-ahead)
- [Old games that show nonsense](#old-games-that-show-nonsense)
- [What is kept on your PC](#what-is-kept-on-your-pc)
- [Hidden games](#hidden-games)
- [Backups, and moving to another PC](#backups-and-moving-to-another-pc)
- [Updating](#updating)
- [Files](#files)

## More scenes

| In the game | With YumeMiru |
|---|---|
| ![A story in columns from top to bottom](pictures/vertical-before.jpg) | ![The story as an English paragraph](pictures/vertical-after.jpg) |
| ![A shop in an old game with a pixel font](pictures/pixel-before.jpg) | ![The shop in English](pictures/pixel-after.jpg) |

Like those in the README, these were drawn for this page, and the English is what YumeMiru made of them.

## The library

Click the small moon in the system tray, next to the clock, to open the window, or open `YumeMiru.exe` again.

![The library](pictures/window.png)

- **Add a game** takes a program from your drive or a window that's open. Or just start a game: YumeMiru asks once whether to translate it. It only asks for games from Steam and those made with a well-known engine, and never for one with an anti-cheat. If it doesn't ask, add the game here.
- **Double click** a cover to start the game. (This can be switched off under **General**.)
- **Click** a cover to choose the game. The other pages then show its settings, names and history.
- **Right click** has the rest: name and note, another cover, the game's folder.

Covers come from Steam's own folder on your PC, from a picture you choose, or they're made from the program's icon. Under **Name and note** you can call a game what you like and write down where you stopped. The game's own files are never changed.

A game can also stay in the library without being translated.

## Settings

At the top left you choose whether you're changing **all games** or only one. A game's own settings win. Whatever isn't at its default has its own **Reset**, and settings that can make things worse ask first.

![The page for the look of the English, with a preview](pictures/look.png)

| Page | What's there |
|---|---|
| Look | Font, size, thickness, spacing, colours, outline, shadow, or a dark box behind the text, all with a preview. Save a look you like and switch between looks |
| Translation | Which translator, or a [model of your own](../README.md#your-own-model), English or romaji or both with the Japanese, what happens to -san and -kun, which part of a full name comes first |
| Keys | Click one and press the keys you want |
| General | Start with Windows, a shortcut in the Start menu (then Windows search finds YumeMiru), history, room on your drive, hidden games, backups, colours of the window |
| Advanced | What is running where, parts of the screen to leave alone (like a score or a chat), a longer wait for games that show a line in pieces, and an instruction of your own for the translator |

Everything is also in `data\settings.toml`. A mistake in that file only resets the line it's in. Restart YumeMiru after changing it.

## Keys

They work while the game is in front.

| Key | |
|---|---|
| Alt+1 | Read the screen again, more carefully, logos included, and translate it anew |
| Alt+2 | Show or hide the English. Nothing is stopped |
| Alt+3 | Pause or resume. Paused, the graphics card is free |
| Alt+4 | Show or hide earlier lines |
| Alt+Page Up, Alt+Page Down | Scroll in the earlier lines |
| Alt+5 | Copy the last line, Japanese and English |
| Alt+6 | Show or hide a small line with the romaji |

A short message on the screen says what a key did. YumeMiru keeps translating while the game is visible behind another window.

## Names

YumeMiru writes down the speakers it meets, with its own guess for the English. To change one, open **Names**, choose the game, and click the English name. The game uses it straight away. You never have to type Japanese.

![The names of a game](pictures/names.png)

Names in kanji can often be read in several ways. YumeMiru takes the reading the game shows in small letters above it, or else the usual one. A rare reading can be wrong, and then the list is the place to put it right.

Japanese often leaves out who is meant. The small button next to a name says whether it's a he, a she or a they, so the translator doesn't have to guess.

**Export** and **Import** at the top of the page are for the names alone, as a small text file to give to a friend. A name you've changed yourself is never replaced.

## Heavy 3D games

The best translator uses about 6.8 GB of the graphics card's memory. In a 3D game that keeps the card busy, a line can then take many seconds. With **Auto**, YumeMiru notices: after several slow lines it changes to the lighter translator for that game, and remembers it.

On a PC with a second graphics chip, usually the one inside the processor, the lighter translator runs there, and the card stays with the game. It needs about 5.5 GB of ordinary memory, so close what you don't need. Measured on the laptop from the README with a 3D game running: 8 seconds a line with the better translator, 1 second with the lighter one.

**Always lighter** and **Always best quality** are under **Translation > Translator** and in the moon's menu, for one game or all. Changing over takes about ten seconds, and the game can stay open. Auto needs both translators; Setup.cmd fetches the one you don't have yet.

## Learning Japanese

![Japanese with its reading and the English above it](pictures/learning.jpg)

Learning mode leaves the game's Japanese on the screen and helps you read it. Above each phrase stands the romaji, which is how it sounds, and above the paragraph the English. To switch it on, go to **Translation > Show the text in** and choose **Japanese, for learning**. In a menu with little room only one of the two is shown, and Alt+6 changes between them.

**Romaji**, in the same list, only spells the Japanese out: 今日は雨だ becomes "Kyou wa ame da". No translator is loaded for it, so it also runs on a weak PC.

Both need [Japanese in Windows](#japanese-in-windows).

## Japanese in Windows

You can play in English without it. But YumeMiru asks Windows how Japanese words are read, and Windows only knows that with its Japanese part. You need it for:

- romaji and learning mode
- names in kanji: without it, the translator guesses how they're read
- choosing which part of a full name comes first

To add it, open the Windows settings, then **Time & language > Language & region > Add a language**, and choose Japanese. Windows downloads it once. It doesn't have to become the language of Windows. Then restart YumeMiru.

## Reading ahead

In some games the next line can be there the moment you click. YumeMiru looks for the story in the game's own files, finds the line you're reading in it, and translates the next few while you read.

It's off until you say yes. In games where it may work (RPG Maker, Unity, TyranoScript and some older engines), a small card asks once. Whatever you answer, you can switch it on or off later: choose the game at the top left of YumeMiru's window, then **Translation > Read ahead**.

It only reads files. The running game isn't touched. Games with an anti-cheat, or with add-ons for playing online, are left alone. Many games pack their story so that it can't be read. Those are translated from the screen as always. It isn't used in learning mode.

## Old games that show nonsense

Some older games show text like `ƒQ[ƒ€` instead of Japanese, or don't start, because they expect a Japanese PC. YumeMiru can start them as if it were one, with [Locale Emulator](https://github.com/xupefei/Locale-Emulator), which you add by hand:

1. Download [Locale.Emulator.2.5.0.1.zip](https://github.com/xupefei/Locale-Emulator/releases/download/v2.5.0.1/Locale.Emulator.2.5.0.1.zip) and unpack it.
2. In YumeMiru's folder, make a folder `runtime\locale-emulator`, and copy everything you unpacked into it.
3. Open `LEInstaller.exe` in that folder once and close it again. One file isn't in the zip, `LECommonLibrary.dll`, and this writes it. You don't have to press any of its install buttons.
4. Click the game in the library, then **General**, and switch on **Start in Japanese locale**. From then on, start the game from the library.

If you want only what's needed, these four files are enough: `LEProc.exe`, `LECommonLibrary.dll`, `LoaderDll.dll`, `LocaleEmulator.dll`.

Locale Emulator has an updater of its own, `LEUpdater.exe`. It's started with every game, and looks online for a newer version. YumeMiru leaves it out, so everything stays offline. If you'd like to keep it, switch on **Locale Emulator looks for updates**, just below.

**Start in Japanese locale** only shows up once the files are there, and only for games it can work for: 32-bit, not made with .NET, and without an anti-cheat. Unlike everything else in YumeMiru, it goes into the running game.

## What is kept on your PC

- **History:** the lines you've read, for each game, to read, search, copy, export or delete.
- **Your own words:** click a line on the History page and type better English. The game shows it from then on.
- **Saved translations,** so that a line you've seen before shows up at once.
- **Detailed records:** off unless you switch them on. They help to find out why a translation went wrong.

![The history of a game](pictures/history.png)

**Incognito**, in the moon's menu and under **General > Incognito**, saves none of this. Switching it on also deletes what was saved since the game was opened. Older files stay.

These files are locked to your Windows account: on another account or another PC they can't be read. Settings, names and your notes about a game are normal text files, and a picture you chose is a normal picture, except for hidden games. Together the locked files may take up 500 MB. Under **General > Room for saved files** you can choose less, down to 50 MB, or more, or no limit. When it's full, a small card asks what to do. Until you answer, nothing is deleted and nothing new is saved. The oldest files go with everything in them, your own words too.

To keep no history at all, switch off **General > Keep a history**.

**General** has a **Delete** button for each game. It removes the history, the saved translations and your own words; the names stay. To delete the names and settings too, right click the game in the library, choose **Remove from the library**, and tick the box.

YumeMiru sends none of this anywhere. A Steam game is started through Steam, as with a click there. And when any program crashes, Windows itself may send a report about it to Microsoft, if that's switched on in Windows.

## Hidden games

**General > Hidden games** opens a page with all your games after you type a PIN. You choose the PIN the first time. Leave it empty if you don't want one: then Enter is enough to open the page, for you and for anybody else. **Change the PIN** is at the top right of the page. Point at a game there and press **Hide**. Its history, its names and what you wrote about it are kept as usual, but under a code name, and it's in no list until you type the PIN. Its files are all locked, also its names, your note and a picture you chose for it.

If you forget the PIN, you can erase the hidden games, which deletes what was saved about them. The games themselves stay.

## Backups, and moving to another PC

The locked files can't be opened on another PC, or after Windows was installed again. So export first: **General > Names and translations** puts the names, your own words, history and saved translations into one file. Import it on the other side. Importing only adds, and what's already there stays. If something saved is damaged and can't go into the file, YumeMiru tells you.

**Advanced** can write all settings into a file and take them from one. If such a file switches on something that YumeMiru warns about, it asks first.

Anyone who has that file can read it. Hidden games are left out of it. They have a backup of their own: open **General > Hidden games**, and **Export...** there puts all of them into one file. To import that file on another PC, hide the same games there first, because nothing of a hidden game is ever added in the open.

## Updating

YumeMiru never looks for updates by itself. To update, quit it (right click the moon in the system tray), unpack the new zip over the old folder, and open Setup.cmd once: it fetches only what changed. Your settings, names and history are in `data`, which isn't in the zip.

## Files

In YumeMiru's folder:

| | |
|---|---|
| `YumeMiru.exe` | The program |
| `Setup.cmd`, `setup\` | Fetches the engine and the models |
| `Uninstall.cmd` | Removes YumeMiru, and asks about your data |
| `runtime\` | The engine, and the models that read |
| `models\` | The translators |
| `data\` | Your settings, names, history, saved translations and the pictures you chose for games. When YumeMiru had to repair the settings, `settings.before-repair.toml` is how they were before |
| `data\log.txt` | What YumeMiru did, for finding mistakes. `log.old.txt` is from the time before, and `engine-translate.log` and `engine-reader.log` are from the engine. `log.txt` holds no text from your games, except when YumeMiru was started with `--records`, `--image` or `--replay` for testing |
