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

Only when the owner asks for it.

1. Start from the latest public code: `git switch main && git pull --ff-only`.
2. `bash scripts/release.sh`, then `bash scripts/package-mac.sh`.
3. Open `dist/slimllm-<version>-macos.dmg`, drag SlimLLM to Applications and open it from there
   (not from Terminal). Ask the owner to try one chat, one picture and one audio export.
   Apps opened this way do not get Terminal's search path, so check that audio export still
   finds ffmpeg.
4. If something fails, fix it on the `mac-changes` branch (rules above) and stop.
5. When the owner says it works, add the file to the existing release, and nothing else:
   `gh release upload v<version> dist/slimllm-<version>-macos.dmg -R scotttheis/SlimLLM`

## Where 1.0.5 stands (2026-12-20)

The `mac-changes` branch holds 1.0.5 plus Mac and Linux fixes, made on Windows and not yet tried
on a real Mac. Start with `git switch mac-changes && git pull`, not from `main`.

GitHub builds and tests each push (the "Mac and Linux" workflow, under Actions). Its Mac run
leaves a `slimllm-mac` download with the `.dmg`. Those machines have no usable graphics card,
so please try by hand:

- Help, About: the macOS version and the chip with its memory are shown, and every link opens.
- The button and the MCP `open_cli` tool that open the terminal chat: a Terminal window opens
  (macOS asks once to allow it).
- New in 1.0.5: the `.MD` and Assistant buttons, Clear history, the side bar icon at the top
  right, and the Folder button in Images.
- One chat, one picture, one audio export.

GitHub's Mac build (2026-12-20) notes:
- MP3 and M4B export need FFmpeg: `brew install ffmpeg`.
- To check: the model list on a Mac still offers the Qwen picture models next to the Mac one (FLUX.2 Klein). Whether they run on a Mac has not been tried.
