# Third-party licences

These are the licence texts of third-party software and model weights that ship with Cue's installer, copied unchanged from the
upstream projects or from the installed package metadata. `NOTICE` (in the install folder and the repository root) explains what is
used for what and lists changes. Cue's own licence is not covered here.

## Model weights (`weights/`)

| Component | Licence | Text |
|---|---|---|
| `icon_detect_v3` (Microsoft OmniParser v2.0), exported to ONNX | MIT | `weights/OmniParser-icon_detect_v3.MIT.txt` |
| CLIP ViT-B/32 (OpenAI; ONNX export by Xenova) | MIT | `weights/OpenAI-CLIP.MIT.txt` |
| Icon ranker (`assets/icon-ranker/ranker.npz`), trained by this project on Widget Captioning / Rico | CC BY 4.0 (data) | see `NOTICE` |
| PP-OCRv4 detection/recognition/classification models inside `rapidocr-onnxruntime` | Apache-2.0 (as stated by RapidOCR) | `python-packages/rapidocr-onnxruntime/LICENSE` |

## Python packages bundled in the sidecar (`python-packages/`)

| Package | Version | Licence (SPDX as declared by the package) |
|---|---|---|
| onnxruntime | 1.32.0 | MIT (plus its `ThirdPartyNotices.txt`) |
| rapidocr-onnxruntime | 1.4.4 | Apache-2.0 |
| opencv-python | 5.1.0.95 | Apache-2.0 (plus `LICENSE-3RD-PARTY.txt`) |
| numpy | 2.5.5 | BSD-3-Clause and others (as declared) |
| pillow | 13.0.0 | MIT-CMU |
| tokenizers | 0.23.3 | Apache-2.0 |
| moonshine-voice | 0.1.6 | MIT |
| websockets | 17.4 | BSD-3-Clause |
| pydantic | 2.14.4 | MIT |
| httpx | 0.28.1 | BSD-3-Clause |
| pyaudiowpatch | 0.2.12.9 | Apache-2.0 |
| pyclipper | 1.4.0 | MIT |
| shapely | 2.2.0 | BSD-3-Clause (plus GEOS and win32 notices) |
| pyyaml | 6.0.3 | MIT |
| six | 1.17.0 | MIT |

PyInstaller's bootloader (GPL-2.0-or-later with the bootloader exception, which permits use in non-GPL programs) also ships in the
sidecar executable. Versions are those used for the build; a rebuild with different versions should refresh these files.

The OpenCV wheel contains an FFmpeg video-I/O library (LGPL). Cue never reads video, so the sidecar build removes that library
(`ml-sidecar/build.ps1`); `LICENSE-3RD-PARTY.txt` is kept because the wheel's other binaries are covered by it.
