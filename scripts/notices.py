#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.md: the licences of all code inside the desktop app.

Run it after changing dependencies, with `npm ci` done in apps/desktop. It downloads nothing."""
import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
DESKTOP = ROOT / "apps/desktop"
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"]
NAMES = ("license", "licence", "copying", "notice", "copyright", "unlicense")


def texts(folder):
    files = sorted(p for p in folder.iterdir() if p.is_file() and p.name.lower().startswith(NAMES))
    return [p.read_text("utf-8", "replace").replace("\r\n", "\n").strip() for p in files]


def rust():
    found = {}
    for target in TARGETS:
        command = ["cargo", "metadata", "--locked", "--offline", "--format-version=1", "--filter-platform", target]
        data = json.loads(subprocess.check_output(command, cwd=DESKTOP / "src-tauri"))
        packages = {p["id"]: p for p in data["packages"]}
        nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
        waiting, seen = [data["resolve"]["root"]], set()
        while waiting:
            now = waiting.pop()
            if now in seen:
                continue
            seen.add(now)
            # Only what ends up in the program, not what builds or tests it.
            for dep in nodes[now]["deps"]:
                if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                    waiting.append(dep["pkg"])
        for package in (packages[i] for i in seen if packages[i]["source"]):
            found[package["name"], package["version"]] = (
                package["license"] or "see below",
                package["repository"] or f"https://crates.io/crates/{package['name']}",
                texts(pathlib.Path(package["manifest_path"]).parent),
            )
    return found


def web():
    lock = json.loads((DESKTOP / "package-lock.json").read_text())["packages"]
    found = {}
    for path, about in lock.items():
        if not path or about.get("dev") or about.get("optional"):
            continue
        name = path.split("node_modules/")[-1]
        page = f"https://www.npmjs.com/package/{name}"
        found[name, about["version"]] = (about.get("license", "see below"), page, texts(DESKTOP / path))
    return found


def main():
    everything = sorted({**rust(), **web()}.items())
    lines = [
        "# Third-party notices",
        "",
        "NEXUS contains the following programs of others. `scripts/notices.py` writes this file.",
        "The source code of each is at its link. The phone app is not distributed as a program;",
        "`apps/mobile/package-lock.json` names what it uses.",
        "",
    ]
    groups = {}
    for (name, version), (licence, page, found) in everything:
        lines.append(f"- [{name} {version}]({page}): {licence}")
        for text in found:
            groups.setdefault(text, []).append(f"{name} {version}")
    for text, users in groups.items():
        fence = "```"
        while fence in text:
            fence += "`"
        lines += ["", "## " + ", ".join(users), "", fence + "text", text, fence]
    (ROOT / "THIRD-PARTY-NOTICES.md").write_text("\n".join(lines) + "\n", "utf-8")
    missing = [f"{n} {v}" for (n, v), (_, _, found) in everything if not found]
    print(len(everything), "programs,", len(groups), "texts; without a text of their own:", ", ".join(missing) or "none")


main()
