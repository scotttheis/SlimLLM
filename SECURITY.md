# Security

SlimLLM runs on your own computer and, if you turn on remote access, can listen on your network.
Please report security problems privately, not in a public issue.

**How to report:** use the repository's **Security** tab, then **Report a vulnerability**
(GitHub private reporting). Say what you saw, the SlimLLM version (shown in the app's About
or in `slimllm --version`), and the steps to reproduce it.

Please do not post API keys, tokens or personal files in a report.

**What to expect:** this is a one-person project. Reports are read as soon as possible, and a
fix ships in a new version. The notes for the latest release say what was fixed.

**Where the sensitive files are:** API keys are in `<data folder>/api_keys.txt`; the Hugging
Face token, if you saved one, is in its own user-only file. Neither is written to logs.
Remote access is off until you turn it on ([docs/REMOTE.md](docs/REMOTE.md)).
