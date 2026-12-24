# a2look

Save an AION 2 character's look, so you can copy it to another character.

Copying a look by hand means taking a screenshot of every slider. With a2look you click through the Customization screen once. It writes down the sliders, colors, hairstyle and so on, and saves them as a page that looks like the game's own screen.

## In short

- **It takes pictures of the game and reads the numbers in them,** like taking screenshots and typing them over, only faster.
- **You do all the clicking.** It never moves a slider or presses a key for you.
- **It doesn't touch the game.** It doesn't read the game's memory, change its files or look at its network traffic.
- **It tells you what it isn't sure of,** so you can check those values yourself.

## How to use it

1. Open the Customization screen in the game, and start a2look.
2. Type a name for the character and press **Record**.
3. Click through the tabs and icons in the game. Scroll each page to the bottom, and hold still for a moment on every view.
4. Press **Stop**. If something was missed, a2look says what. Go back to that page and it fills in the rest.
5. Save the look, and open it in your browser while you set up the other character.

To see what's left to change, record the second character too and press **Compare**.

You can also use screenshots you already have, with **From screenshots...**

## Can I get banned for using it?

Nobody but the game's publisher can promise that you won't. This is what a2look does and doesn't do, so you can decide for yourself.

What usually gets players banned is software that plays for them or changes the game: bots, macros and cheats. a2look does none of that.

| It does | It doesn't |
|---|---|
| Copy the picture on your screen, as a screenshot tool does | Read or change the game's memory |
| Ask Windows which window belongs to AION 2 | Put any code into the game |
| Read the text in that picture on your own PC | Send clicks or keys to the game |
| Save a file where you choose | Change the game's files or read its network traffic |

It gives no advantage in play either: every value it saves is one you can already see on your own screen.

Some things to know:

- We found no official AION 2 rule about tools that only read the screen. This tool isn't approved by the publisher, and rules can change. If you want to be sure, ask their support first. You use it at your own risk.
- a2look leaves its own window out of screen captures, so it doesn't end up in its own pictures. You won't see it in your screenshots or streams.
- The careful way: take screenshots in the game, close the game, and then use **From screenshots...** That way a2look never runs next to the game.

## Privacy

Your pictures and looks stay on your PC. The first time, a2look downloads the files it needs to read text (about 31 MB, from modelscope.cn). It doesn't upload anything.

A saved look has pictures of your character and the name you typed in it. Keep that in mind when you share one.

## What you need

- Windows 10 or 11, and the game in English
- The game in a window or borderless. In exclusive fullscreen the pictures may come out black

It has been used on one 7680x2160 screen. Other sizes are tested with drawn and rearranged pictures, not yet with the real game.

## Get it

1. Download the zip from the [newest release](https://github.com/AndJustisForAll/a2-looks/releases/latest) and unpack it.
2. Start `a2look.exe`. There's nothing to install.

**Windows may say it's from an unknown publisher.** That's because the program isn't signed, which costs money. Click **More info > Run anyway** if you trust it. Each release lists a checksum, so you can check that your download is the real one. Only download a2look from this page.

**If it says `VCRUNTIME140.dll` or `MSVCP140.dll` is missing,** install [Microsoft's Visual C++ runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe). Most gaming PCs already have it.

## Build it yourself

You don't need to know how to program. You need Windows 10 or 11, an internet connection and several GB of free space.

1. **Install Microsoft's C++ tools.** Get the [Build Tools for Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/), and tick **Desktop development with C++** when it asks what to install. Skip this if you already have Visual Studio with that option.
2. **Install Rust** from [rustup.rs](https://rustup.rs). The standard choices are fine. If you already have it, run `rustup update`: it has to be version 1.95 or newer.
3. **Get the code.** Click **Code > Download ZIP** at the top of this page and unpack it. Or, with git:

   ```
   git clone https://github.com/AndJustisForAll/a2-looks.git
   ```

4. **Open a terminal in that folder.** In File Explorer, open the folder that has `Cargo.toml` in it, type `powershell` in the address bar and press Enter.
5. **Build it:**

   ```
   cargo build --release
   ```

   The first time, this downloads the libraries it uses and takes a few minutes. After a change it's much faster.
6. **Start it.** The program is `target\release\a2look.exe`. You can copy that file anywhere.

If something goes wrong:

- **`cargo` isn't recognized:** close the terminal and open a new one, so it notices that Rust was installed.
- **`link.exe` not found:** the C++ tools from step 1 are missing.
- **Access is denied for `a2look.exe`:** it's still running. Close it and build again.

To run the tests, use `cargo test`.

A program you build has the folder names of your PC in it, and those often include your Windows user name. Keep that in mind if you want to share it.

## Help out

Forks and pull requests are welcome. Please keep to these rules:

- Only read the screen. A change that reads the game's memory, puts code into it or sends clicks or keys won't be accepted.
- Never hide a doubt. A value that may be wrong has to stay flagged.
- Run `cargo test` first. It draws its own stand-in for the game's screen, so you don't need the game. The tests with real screenshots skip themselves, as those pictures aren't in this project.

| File | What it does |
|---|---|
| `src/bin/a2look.rs`, `src/bin/a2look-cli.rs` | The window and the command line |
| `src/screen.rs` | Finds the game's window and copies the picture. Everything that deals with Windows is here |
| `src/reader.rs`, `src/ocr.rs`, `src/lists.rs`, `src/menus.rs` | Turn one picture into settings |
| `src/record.rs`, `src/scroll.rs`, `src/session.rs` | Put many pictures together into one character |
| `src/names.rs` | The settings the game has on each page. If the game adds or renames one, change it here |
| `src/page.rs`, `src/page.html` | The saved page |

## License

[MIT](LICENSE): use it, change it and share it, as long as you keep the license text with it.

This is a fan project. It isn't made or approved by NCSOFT. AION 2 and the small pictures of its screen in this project belong to their owners.
