# Getting a model

A model is a file SlimLLM runs on this computer. You never have to find or download one by hand: the model lists show what is here, what suits your graphics card, and what you can download.

## Where models come from

- **Found on this PC.** SlimLLM looks in its own models folder, in LM Studio's folder, in the Hugging Face cache, and in any folder you added. A model found there is listed as ready. It is used where it is; nothing is copied or moved.
- **Suggested for your graphics card.** Models that suit the card in this computer and are not here yet. The list shows their size, for example "8.7 GB · not on this PC yet".
- **Downloaded from Hugging Face.** The app fetches the file the first time you ask for it, checks it, and keeps it in the models folder.

## The model list

Chat's model picker (right side, under **Model**) has three parts:

1. **Ready models** at the top: they are on this PC and can be loaded now. A model from another program has a small grey note, such as "from LM Studio" or "from a folder you added".
2. **Suggested for your graphics card**: models to download.
3. **More models ▶**: collapsed; open it to see the rest.

At the bottom, **Look in another folder...** lets you pick a folder that holds `.gguf` files. It is remembered.

Status under the list says **Not downloaded · 8.7 GB** until you choose a model that is not here yet.

## How suggestions work

SlimLLM reads your graphics memory and applies one rule across Chat, Audio, Voice and Images: it suggests the largest known model size that fits, plus the next smaller size; when memory cannot be read, it suggests the smallest known size. Models with a larger known need stay listed with that need shown, while models without an estimate are not used to choose suggestions. Audio's figures are estimates, and Voice's required models use the CPU so they need no graphics memory.

## Load downloads the first time

Pick a model that is not on this PC and press **Load**. The app first checks that the drive has enough free space (the model's size plus 1 GB). If it does not, you see a message such as "Needs 12.4 GB free on C:; 8.1 GB is free", and nothing starts.

When there is room, the status shows **Downloading 27 %** with "2.4 of 8.7 GB" under it and a progress bar. When the download is checked, the model loads as usual, and from then on it is an ordinary ready model.

- **Stop**: the button where **Unload** would be stops the download. Nothing is lost.
- **Load again**: continues from where it stopped.

## Hugging Face

Some models need a Hugging Face account and a Read token. The chip at the bottom right of the status bar shows the state:

- Grey **Hugging Face**: not connected; nothing needs it. Click it to connect.
- **Hugging Face ✓ name**: connected. Click it to disconnect.
- A purple **Connect to Hugging Face** pill: the model you chose needs sign-in. Pressing **Load** opens the connect dialog.

The token is saved privately on this PC and is never shown again.

## Commands and tools

| What you want | App | Command line | MCP tool |
|---|---|---|---|
| See all models and their state | model lists | `slimllm models list [--kind chat\|audio\|voice] [--json]` | `models_list` |
| Look for models already on this PC | **Refresh** / **Look in another folder...** | `slimllm models scan [--folder PATH]` | `models_scan` |
| Download a model | **Load** / **Get** | `slimllm models get <id>` | `models_get` |
| Check a download | progress bar | (shown by `get`) | `models_get_status` |
| Stop a download | **Stop** | Ctrl+C (run `get` again to continue) | `models_cancel` |
| Hugging Face status | chip | `slimllm hf status` | `hf_status` |
| Save a Hugging Face token | connect dialog | `slimllm hf connect` (asks for the token; never typed as an argument) | `hf_connect` |
| Delete the saved token | chip menu | `slimllm hf disconnect` | `hf_disconnect` |

Over MCP a token is never accepted or returned; connect in the app or the command line instead.

## Good to know

- Downloads are resumable: an interrupted or stopped download keeps its partial file and continues.
- Files are checked against their SHA-256 fingerprint before they count as ready.
- `slimllm models list` shows Chat, Audio and Voice models together; Audio and Voice also have their own pickers.
- Screenshots below were taken during the 18.21 real run on this PC.




See also: [SETUP.md](SETUP.md) for first-run setup, [GUI.md](GUI.md) for the desktop app, [MCP.md](MCP.md) for the tools.
