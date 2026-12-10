# Cue

![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Platform: Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%2F11-0078d4)
![Built with Tauri v2, Rust, React, Python](https://img.shields.io/badge/built%20with-Tauri%20v2%20%C2%B7%20Rust%20%C2%B7%20React%20%C2%B7%20Python-444)

Cue is a small AI assistant that floats on top of your Windows desktop. It listens to a call or meeting and answers questions about it, and it can also show you where to click in any app, step by step.

![The Cue HUD showing a live transcript line](assets/screenshots/hud-pill.png)

![The answer card, with sample text from a test run](assets/screenshots/hud-card.png)

## What it does
- **Listens and answers.** It transcribes your microphone (**Me**) and your computer's audio (**Remote**) on your own machine. Ask a question and an AI model of your choice replies with short bullets and code.
- **Guides you through apps.** Say "walk me through saving a file" and Cue draws a ring on the right button, then moves to the next step when you click it.
- **Stays out of the way.** The HUD never takes keyboard focus, and screen-sharing and recording tools do not capture it.

## Get started
Cue is early-stage and runs on Windows 10 (2004+) and Windows 11. There is no download yet, so build it from source. You need Rust, Node 22+, pnpm and WebView2 (included in Windows 10/11).

```powershell
pnpm install
pnpm tauri dev
```

A pill appears at the top of the screen. Hover it to see its buttons: start listening, ask a question, show the answer, switch between **Copilot** and **Tutor**, and open **Settings**. `Ctrl+Space` hides or shows it.

**Pick an AI.** Open Settings, choose a provider and paste your API key. Google Gemini (has a free tier), OpenAI, OpenRouter and Groq are built in. For a fully local setup choose **Ollama (Local)**: it needs no key and nothing leaves your machine, though small local models give weaker answers.

## Privacy
- Speech recognition runs on your machine. Audio is never saved or sent anywhere.
- Text goes only to the AI service you choose, and only when you ask for an answer: your question and the last few transcript lines.
- For walkthroughs the model sees the app's name and the labels of its buttons and menus, never window titles, file names, text fields or screenshots.
- Your API key is kept in Windows Credential Manager. Cue stores no screenshots, audio or transcripts.

## Learn more
Custom tutorials, settings, tests and how it is built are in [DEVELOPMENT.md](DEVELOPMENT.md).

## License
[MIT](LICENSE). Bundled models and datasets keep their own licences; see [NOTICE](NOTICE) and `licenses/`.
