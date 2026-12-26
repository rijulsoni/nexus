# Security

NEXUS lets one computer see and use another, so a mistake in it can do real harm. It is an early preview, and nobody outside the project has reviewed it. Do not rely on it where that matters.

## Reporting a problem

Please do not open a public issue. Use **Security › Report a vulnerability** on the GitHub page of this repository. Say which version and systems you used, what you did and what happened. Leave out passwords, pairing codes and private files.

This is a small project without fixed response times. Only the newest version gets fixes.

## What counts

Above all: reaching a computer without having been paired, doing more than was allowed, input or a camera that goes on after it was stopped, files that land outside their folder, and anything that lets the network crash NEXUS.

The [threat model](docs/threat-model.md) describes what NEXUS promises and what it knowingly does not, for example that someone who holds a computer you let in without asking can use yours.
