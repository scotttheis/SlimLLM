# Images

On Windows, image model files are kept in the `Image` folder inside your models folder; on macOS,
in `<data>/image-models`. The first picture-model download records the folder as `[images]
models_dir` in `slimllm.toml`, so newer versions keep using it. Change that line to move it.

Images makes pictures on this computer. You describe what you want in ordinary words, SlimLLM
makes a picture, and you ask for changes the same way ("make it nighttime and keep her face and
clothing"). Everything runs locally on your NVIDIA graphics card; nothing is sent to a website.

In the desktop app, the switch at the top (**Chat | Audio | Images | Assistant**) shows **Images** when Images is on.
Open Images, type a description and press Send. The picture appears in the conversation while it
is made, with progress and a **Stop** button. Each finished picture is kept as its own result.

**Several at once.** While a picture is made, **Send** is **Queue**: the message waits and starts
by itself. Press **New** first to queue a separate history; without it, the message goes on in the
open one. The waiting pictures are listed above **Pictures**, where **×** takes one out. **Stop**
stops only the picture being made. When the queue cannot go on (the model was unloaded, or a
picture could not start) it waits for **Continue**. The queue is lost when the window closes.

## What you need

- On Apple Silicon with macOS 26, Images uses Metal and the 5.3 GB FLUX.2 Klein 4B model bundle.
  Generation and reference-image editing were tested on a 16 GB M2.
- On Windows, the model list starts with two suggestions for your graphics card: one for
  everyday pictures and edits, and one uncensored. Larger cards get larger, better Qwen-Image
  files; cards under 8 GB are offered FLUX.2 Klein 4B for everyday pictures. All of them take
  plain sentences and use NVIDIA CUDA. A Qwen-Image bundle is a large download (about 24 GB or
  more); that is the file size, not the graphics-memory requirement. Only a 24 GB graphics card
  has been tested.
- Press **Install** on the Images tab (or run `slimllm setup --images`) to get the engine and
  its dependencies. Get the picture model from the model list.
- Chat and Images share the graphics card; see "The graphics card is shared" below.

## What you can do

- **Make a picture:** describe it. Give a size in words or as `--size 1024x1024` if you want.
- **Change a picture:** type what to change or add. The latest picture is changed by default and
  the result is a new picture. The earlier one stays as it was.
- **Keep talking:** inside one chat a follow-up ("make it darker", "same one with a hat") builds
  on what came before. The last finished picture goes to the model together with your new words.
  Only that one picture is sent, because every picture costs graphics memory: something seen
  only in an older picture is not remembered. The earlier prompts (the last 6, about 1500
  characters) are saved with each result but not repeated to the model: it draws whatever the
  words name, so an old "a red apple" turned a green apple red again two messages later.
- **Change an older picture:** press **Edit this** under it. The prompt box shows that picture, and
  your next message changes it instead of the newest one. The one after that goes on from the new
  result. Press the button again, or the × in the box, to let it go.
- **Look closer:** click a picture to see it large. A click puts it away, a drag does not. The wheel
  or a double-click zooms in; a click then goes back to fitted.
- **Start over:** tick **Start from scratch** under the prompt box to ignore the memory for one
  message, or press **New** for an empty chat that remembers nothing.
- **Start from your own picture:** attach up to three picture files (PNG, JPEG or WebP).
- **Try again:** make the same request again with a new random seed.
- **Keep, rename, open and delete** conversations, and **export** a finished picture to a file.

## Use your own model

Open **Images → Model and settings → Add my own model** and choose a folder. SlimLLM uses the
files in place and remembers the choice for the next picture. Pick the built-in model from the
same menu to switch back. Switching unloads the previous picture model.

A FLUX.2 Klein 4B distilled bundle is recognized if its folder has one `flux-2-klein-4b-*.gguf`
transformer, one `Qwen3-4B-*.gguf` encoder, and `flux2-vae.safetensors`. For another compatible
split model, put a `slimllm-image.toml` file next to your weights. Use relative paths and the
sampling settings recommended for your model. Reference-image editing requires a model that
supports reference inputs.

```toml
name = "My FLUX.2 Klein 4B"
diffusion_model = "flux-2-klein-4b-Q4_0.gguf"
text_encoder = "Qwen3-4B-Q4_K_M.gguf"
vae = "flux2-vae.safetensors"
sampler = "euler"
steps = 4
cfg = 1.0
```

MCP exposes the same controls through `image_models` and `image_select_model`.

## Ask for a picture in Chat

You do not have to open Images first. In Chat, say what you want ("can you draw me a fox in the
snow?"). When Images is set up, the chat model can answer with a card: **Did you mean to draw
this?** with the description it would give the picture model. Nothing is drawn yet.

- **Yes, draw it** (or type "yes", "ok", "go ahead" and so on): the chat answers "Okay", the
  window switches to Images, starts a new picture chat and makes the picture.
- **Change:** say what to change in your own words; the model writes a new card. Only the
  newest card has buttons.
- **Cancel** (or say "no", "never mind", "don't draw that"): nothing is drawn, and the chat goes on.
- **"Want me to draw it?"**: when an answer ends with an offer like that, a typed or spoken "yes"
  shows the card at once, whether or not the chat model knows how to ask for a picture.
- **The picture icon under an answer** turns that answer into the same card.
- **Draw this** (the button next to Send): the same for the text in the box, or, when the box is
  empty, for the last thing either of you said.

The prompt is written from the message and the few before it, so "draw him in the rain" knows who
he is. A prompt the model already wrote out in quotes is taken word for word. If the model cannot
answer, the message itself is put on the card.

Each picture asked for this way starts a new picture chat.

Chat models differ in how readily they ask for a picture; those that do not still have
the **Draw this** button.

## Improve (24 GB cards)

**Retry** deletes that picture (and its copy in the Output folder) right away and makes a new
one in its place. A copy you saved yourself with Save or Export stays.

On a graphics card with 24 GB, each finished picture has an **Improve** button next to **Retry**.
It makes a slower, better-quality edit of that picture and puts it below, marked "Improved". The
original stays. Smaller cards do not show the button.

You can also type `improve the image`, `improve it` or `make it better quality` (nothing else in
the message) to improve the latest finished picture.

The first use downloads the Improve model (about 14 GB) into
`<images folder>/qwen-image-2.1-omni-improve`, with the usual progress bar, and then improves. A
picture takes about 2 minutes, plus a model switch of up to a minute: once to the Improve model,
and once back when you next make an ordinary picture.

AI tools use `image_improve`; see "Through MCP".

## Upscale

**Upscale** under a finished picture offers 2x, 4x, 6x and 8x, with the resolution each gives.
The larger picture appears as a new card below; the original stays. It uses Real-ESRGAN
(`RealESRGAN_x4plus`, 64 MB, downloaded at the first use into `<models>/Image/upscale`) on the
graphics card, in small parts, and unloads nothing. The model enlarges 4 times; 2x is that
shrunk to half, and 6x and 8x are that stretched further, so they are bigger but hold no more
detail than 4x. Results over 100 megapixels are not offered. Editing after an upscale works on
the original picture.

## Load and Unload

The right bar of the Images tab shows whether the picture model is **Not loaded**, **Loading...**
or **Loaded**. **Load** takes the graphics card from Chat and reads the model in (up to about a
minute; it draws one tiny throwaway picture to do it, which is not saved), so your first picture
starts sooner. If a Chat model is loaded, the window asks before unloading it. It stays there until you press **Unload**, which gives the card back.
In the window nothing unloads by itself. After a picture the model stays loaded until you press
**Unload** (or **Release** on the bar in Chat), or close the window; Chat waits until then.
Without **Load**, the command line gives the card back when it finishes, and AI tools a minute
after the last picture.

## Command line

```text
slimllm image create "a red cube on a blue ball" [--size 1024x1024]
slimllm image edit "make it nighttime" --conversation ID [--turn T] [--picture PATH]
slimllm image retry CONVERSATION TURN
slimllm image status
slimllm image list
slimllm image show CONVERSATION
slimllm image export CONVERSATION PATH [--turn T] [--overwrite]
slimllm image rename CONVERSATION "New title"
slimllm image delete CONVERSATION --yes
slimllm image release [--force]
```

`create`, `edit` and `retry` wait and print the progress. `release` gives the graphics card back
(see below). `delete` needs `--yes`, because it removes the pictures for good.

## Through MCP (for AI tools)

The same work is available to AI tools through fifteen MCP tools:

- `image_create`: make a picture from a description; it returns at once. Without `conversation`
  it starts a new chat. With `conversation` it continues that chat (see "Keep talking"); add `fresh: true` for a plain new picture in it.
- `image_prompt`: turn a request into a detailed picture prompt with a chat model (`request`,
  optional `model`). It only writes the words; to draw, call `image_create` after the person
  agrees. If no model can answer, you get the request back unchanged.
- `image_edit`: change a saved picture, or start from picture files.
- `image_retry`: make a turn again with a new seed; the old picture is deleted.
- `image_improve`: make a finished picture again, better, as a new turn (24 GB cards; see
  "Improve"). If the model is missing, the answer says to get it with `models_get`.
- `image_upscale`: a finished picture at 2, 4, 6 or 8 times the width and height (`factor`).
- `image_load`: load the picture model ahead of time; it returns when the model is in the
  graphics card and keeps it there until `image_release`.
- `image_status`: progress, the plan SlimLLM chose, the memory reading, whether the model is
  loaded (`loaded`) and whether the model, engine and CUDA libraries are ready. Use
  `wait_seconds` to wait for a job or a load.
- `image_stop`: stop the running picture.
- `image_list`: list the conversations, newest first.
- `image_get`: read one conversation or turn, with the file path of each picture, the earlier
  prompts behind it (`memory`) and, when the model got more than the prompt, that text (`sent`).
- `image_export`: copy a finished picture to a file you name.
- `image_manage`: rename a conversation, delete it, or `clear_all` (both need `confirm: true` and an
  Output folder; see "Output folder"). `undo` with a `turn` and `confirm: true` takes that one
  turn out and deletes its picture and Output folder copy.
- `image_output`: see the Output folder, pick it (`set`), or copy the pictures not yet in it (`copy`).
- `image_release`: give the graphics card back.
- `image_folder`: the full path of the pictures folder; `open: true` also shows it on screen.

The four "make" tools take the graphics card from Chat while they work. AI tools should ask you
before they start a picture, read a picture file, or write an export.

## Where pictures are kept

Pictures are kept in your SlimLLM data folder under `images\conversations\`. One conversation is
one folder. The **Folder** button at the top right of the Images tab is for your
Output folder (below), not for this place: the first time it lets you pick one, and after that it
opens it. A picture is never overwritten: a change is a new result, and an export is a copy you
choose the location of. Deleting a conversation removes its pictures from this place; copies in your
Output folder stay.

## Output folder

Pick an **Output folder** and SlimLLM copies every finished picture into it, whoever asked for it:
the window, the command line or an AI tool. AI tools use `image_output` to see, pick or catch up
the folder.

- **What is copied:** finished pictures only. Pictures you attached are your own files and are not
  copied. When you pick a folder, the pictures already made are copied too.
- **Names:** the date and time, then the chat's title, for example
  `2026-12-12_14-03-22_A red fox.png`. A taken name gets `_2`, `_3` and so on: nothing is
  overwritten.
- **If the folder cannot be reached:** the picture is still made, and it is copied later.
- **Delete and Clear history:** the conversation is deleted for good, after each of its pictures is
  confirmed to be in the Output folder. If a picture cannot be copied, or one is being made, that
  conversation is kept and you are told. Without an Output folder nothing is deleted. Clear history
  does this for every conversation. The command line's `slimllm image delete` copies first too.

## The graphics card is shared

Chat, Audio and Images use the same graphics card, one at a time. While Images works, it takes the
card from Chat, and it gives the card back when the picture is done. Audio and Images also wait for
each other. If a program stops in the middle and keeps the card, run `slimllm image release`
(or `image_release` through MCP). `--force` takes the card even from another program that holds it;
use it only when you are sure that program is not working.

## Smaller graphics cards

Before a picture, SlimLLM reads how much graphics memory and computer memory are free and picks
a plan: keep the whole model on the card when it fits, or keep parts in computer memory and move
them as needed, or read parts from the disk when computer memory is short. The picture size is
limited to what fits.

These plans were tested only by simulation on a 24 GB card (each memory size was given to the
planner and the real pictures were made on the 24 GB card). No real 8, 12 or 16 GB card has been
tested. See `docs/ENVIRONMENT.md`, "Images on smaller graphics cards".

## Measured times and quality

Measured on an RTX 3090 (24 GB) with the image model at 8 steps, in task 19.69 (2026-12-11), using
the installed program and MCP tools:

| Step | Time |
|---|---|
| New picture | about 14 s (the first one after start takes about 20 s, because the model loads) |
| Change a picture | about 18 s |

Quality was checked by a separate picture-checking model against 30 yes/no checks for the 11 test
pictures:

| What was checked | Result |
|---|---|
| Things the prompt asked for are in the picture | 93 % (28 of 30) |
| Things the change asked to keep stayed the same | 100 % (6 of 6) |
| Changes asked for were made | 86 % (6 of 7) |

The reference runs on the same pictures scored 93 to 97 % on the first row. Simulated
small-card runs took about 13 s per new picture and 16 s per change.

## Known limits

- Some requests are missed. A "make it daytime" change was missed by every test run, so do not
  rely on time-of-day changes yet.
- The result depends on the random seed. Use "try again" for another version.
- Small graphics cards have not been tested with real pictures.
- `slimllm setup` and `setup --status` do not yet know about the image engine. Install it with the
  app's Setup, or through the MCP tool `setup_install` with `image_engine: true`.
- A picture that fails before it starts (for example, no CUDA libraries) can leave an empty
  conversation in `image list`. Delete it with `slimllm image delete ... --yes`.
- `slimllm image create` does not print the plan line; `image status` and `image_status` show it.

## Troubleshooting

| Message | What to do |
|---|---|
| "The image model is not on this PC yet" | Get it from the model list, then try again. |
| "The image engine is not installed yet" | Use Setup in the app, or `setup_install` with `image_engine: true`. |
| "Images needs NVIDIA's CUDA libraries ... Download them once in Setup." | Download them in Setup (about 459 MB). |
| "A picture is already being made" | Wait for it, or press Stop. |
| "The graphics card has only ... free" | Close other programs that use the card (games, other AI tools), then press Retry. |
| "This PC has only ... of memory free" | Close other programs, then press Retry. |
| "This picture (WxH) does not fit in the free graphics memory" | Ask for a smaller size, or close other programs. |
| "... could not be opened as a picture" | The file is not a PNG, JPEG or WebP picture, or it is damaged. |
| "The graphics card is held by ..." | Run `slimllm image release`. Use `--force` only if the other program is not working. |
| "Stopped." | You pressed Stop, or `image_stop` was called. Nothing is wrong. |

If a picture fails with a message not listed here, note the message and the conversation ID and
report them.
