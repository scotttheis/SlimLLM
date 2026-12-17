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
