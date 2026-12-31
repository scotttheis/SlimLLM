# Mac beta: how to send changes back

The Mac version is in beta. **If you are an AI working on this code on a Mac, follow these steps.**

1. Start from the newest `main`: `git fetch origin`, then `git switch -c mac-changes origin/main`.
   If `mac-changes` already exists, check for work on it that is not in `main` before reusing it,
   and tell the person. Do not discard it.
2. Make the fixes, then build and test them on the Mac.
3. This repository is **public**. Commit no personal or work information: no names, work email,
   computer names, folder paths, addresses, tokens or logs. Use the repository owner's GitHub
   `noreply` address as the commit email.
4. In the commit message, say what changed, what was tested on the Mac and what was not.
5. Ask the person before pushing, then run `git push -u origin mac-changes`.
   **Never push to `main`**, and do not create tags or releases.
6. Tell the person it is pushed. The changes are checked and packaged on the Windows computer.

`main` is replaced by each Windows release, so changes pushed there would be lost.

## Making the Mac download

GitHub makes it: the "Mac and Linux" workflow (under Actions) builds, tests and packages every
push to `mac-changes`, `linux-changes` and `release-*`, and leaves a `slimllm-mac` download with
the `.dmg`. To make one on a Mac: `bash scripts/release.sh`, then `bash scripts/package-mac.sh`.

A published release cannot be changed, so never try to add a file to one: a Mac fix goes out
with the next version.

## Where 1.0.8 stands

1.0.8 holds all Mac and Linux fixes sent back so far, so start new work from `main`. GitHub's
Macs have no usable graphics card, so please try by hand:

- Help, About: the macOS version and the chip with its memory are shown, and every link opens.
- The button and the MCP `open_cli` tool that open the terminal chat: a Terminal window opens
  (macOS asks once to allow it).
- The Assistant tab, and the GPU notice in Chat, Audio and Images, also with a Chat model loaded.
- Audio: Cmd+A and Cmd-click select lines, and a narrator's name stays inside its column.
- One chat, one picture, one audio export. MP3 and M4B need FFmpeg: `brew install ffmpeg`. Apps
  opened from Applications do not get Terminal's search path, so check that FFmpeg is found.
- The model list on a Mac still offers the Qwen picture models next to the Mac one (FLUX.2
  Klein). Whether they run on a Mac has not been tried.

## The Assistant tab (after 1.0.8, not yet in a release)

GitHub's builds compile and test it, but nobody has seen it drawn on a real Mac. Please try
([docs/AVATAR.md](docs/AVATAR.md)):

- Put a `.vrm` file in the folder that **Folder** opens: the character shows, with outlines and
  nothing black or garbled, and the rest of the window still draws correctly.
- Turn, move and zoom it; it blinks and breathes, and its eyes follow the mouse.
- **Gestures**: a dance, a foam hammer (**Bonk**) and a few moods, among them **Blushing**.
- A background picture, an animated GIF and a slideshow.
- Voice with **Preview**: the mouth follows the words.
- The fan and processor load while it stands on screen for a few minutes.
