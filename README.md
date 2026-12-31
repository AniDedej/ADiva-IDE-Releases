# ADiva IDE

ADiva is a desktop IDE with AI agents built in. You say what you want, agents work on copies of your project, and you decide which of their changes go into your files.

![A mission in ADiva: the plan, the agents at work and what needs you](screenshots/mission.png)

**[Download the latest version](https://github.com/AniDedej/ADiva-IDE-Releases/releases/latest)**

## What it does

ADiva has a code editor, a debugger, a test view, a terminal and Git. All of them work without AI too.

![The editor](screenshots/editor.png)

For AI, you connect a model of your choice: Anthropic, OpenAI, Google Gemini, DeepSeek, OpenRouter, or one that runs on your computer with Ollama, LM Studio or llama.cpp. ADiva can also work with Claude Code, Codex and Gemini CLI. ADiva is free. The provider charges you for its models.

Each agent works on its own copy of your project. You accept or reject its changes one by one. You also choose what agents may do without asking.

![Reviewing a change that an agent made](screenshots/review.png)

Run and Debug are set up when you open a project. Android apps run on a phone or an emulator.

![The debugger, stopped at a line](screenshots/debugger.png)

## Install

You need [Git](https://git-scm.com) on your computer. All files are on the [download page](https://github.com/AniDedej/ADiva-IDE-Releases/releases/latest), each with a `.sha256` file to check it.

**Linux** (64-bit Intel or AMD, as new as Ubuntu 24.04; older systems may work). Download the `linux-x64.tar.gz` file and run:

```sh
tar -xzf ADiva-IDE-*-linux-x64.tar.gz
cd ADiva-IDE-*-linux-x64
./install.sh
```

This installs ADiva for your user, without root. You find it in the menu, or start it with `adiva`.

**Windows** (Windows 11, 64-bit). Run the `setup-x64.exe` file. It is not signed yet, so Windows may show a warning: choose **More info**, then **Run anyway**. The `windows-x64.zip` file is the same program without an installer.

**macOS** (macOS 12 or newer, Apple silicon and Intel). This is a preview. Open the `macos-universal.dmg` file and drag ADiva to Applications. macOS stops the first start: go to **System Settings → Privacy & Security** and choose **Open Anyway**.

> The Windows and macOS versions are built automatically on GitHub. We haven't tested them on a real computer yet, so please report anything that doesn't work.

ADiva looks for new versions once a day and tells you when there is one.

## First steps

1. Start ADiva. A short setup asks for your language, a theme and a model. You can skip any of it.
2. Open a folder. ADiva asks whether you trust it before it runs anything from it.
3. Write what you want in the box at the top, for example "Add a dark mode". Agents need a Git repository, and ADiva offers to make one.
4. When the work is done, look at it in **Review**.

The user guide comes with every download, as `USER_GUIDE.md`.

## Languages

| | Languages |
|---|---|
| Completion, errors, debugging | C, C++, C#, Go, Java, JavaScript, Kotlin, Python, Rust, TypeScript |
| Tests | the same, without C and Go |
| Colours | about 20 more, such as HTML, CSS and PowerShell |

ADiva can download many of the tools these need. An extension can add another language. The interface is in English and French.

## Extensions

![The list of extensions in Settings](screenshots/extensions.png)

An extension can add a language, a debugger, a model provider, a window or a tool for agents. The [wiki](https://github.com/AniDedej/ADiva-IDE-Releases/wiki) shows how to write one, and [extension-kit](extension-kit) has the examples. ADiva comes with extensions for its languages and model providers, and you can uninstall the ones you do not need. There is no marketplace yet: you install extensions from a folder or a zip file.

## Something does not work?

Choose **Report a Bug…** in ADiva, or [open an issue](https://github.com/AniDedej/ADiva-IDE-Releases/issues/new/choose). English and French are both fine. Issues are public, so leave out passwords and private names.

Please report security problems with the [private form](https://github.com/AniDedej/ADiva-IDE-Releases/security/advisories/new) instead.

## Licence

ADiva IDE is made by AD Developments and comes under the [ADiva IDE End-User Licence](LICENSES/EULA.txt). It is free to use, at work too, and its source is closed. [LICENSE.md](LICENSE.md) says which licence covers the extension kit and the wiki.

The model scores in [abilities.json](abilities.json) are worked out from the public results of [LMArena](https://huggingface.co/datasets/lmarena-ai/leaderboard-dataset) and [Epoch AI](https://epoch.ai/data), both under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

ADiva contains software by others. `THIRD_PARTY_NOTICES.md` in every download lists it.
