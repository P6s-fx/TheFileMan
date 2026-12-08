# Security policy

P6 File Manager reads your files, runs a terminal and talks to AI providers, so we take security reports seriously.

## Reporting a vulnerability

**Do not open a public issue.** Report privately in one of these ways:

1. On GitHub: **Security → Report a vulnerability** in [P6s-fx/TheFileMan](https://github.com/P6s-fx/TheFileMan/security/advisories/new).
2. By email to **info@p6s.in**, with "P6 File Manager security" in the subject.

Please include the version, your operating system, the steps to reproduce, and what an attacker could achieve. A proof of concept helps, but do not access other people's data or files to make one.

## What to expect

- We acknowledge your report within **5 working days**.
- We confirm or rule out the problem and share a plan within **15 working days**.
- We fix confirmed problems in a new release and credit you in the release notes, unless you prefer not to be named. Please give us a reasonable time to ship the fix before you publish details.

## Supported versions

Until 1.0, only the latest release gets security fixes. After 1.0, the latest minor release does.

## In scope

Examples of what we want to hear about:
- reading, changing or deleting files outside what the user asked for, including through archives (path traversal) or the built-in viewer;
- anything that lets content inside a file (a document, an archive, an AI answer) run code, change files or leak data;
- AI tools reaching private folders, sensitive files or paths outside the indexed folders;
- API keys leaving the OS keychain, or appearing in files, logs or the UI;
- weaknesses in the MCP server (`p6 --mcp`), the IPC layer or the update process.

The design and the threat model are in [docs/05-SECURITY.md](docs/05-SECURITY.md).

## Out of scope

- What an AI provider does with the data you choose to send it. See the provider's terms; use a local model for sensitive files.
- Attacks that need an attacker who already controls your user account or your machine.
