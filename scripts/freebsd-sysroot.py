"""Builds a FreeBSD amd64 sysroot that rust-skia cross-compiles against.

The sysroot holds the C and C++ headers and libraries of a FreeBSD release's base set, plus the
named ports packages and the packages they depend on, which install to `/usr/local`. Unpacking
`.pkg` files needs `bsdtar`, because they are zstd-compressed.

Usage: freebsd-sysroot.py <root> <release> <package>...
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request


def main():
    root, release, packages = sys.argv[1], sys.argv[2], sys.argv[3:]
    # The sysroot is built next to its final path and renamed at the end, so an interrupted run
    # never leaves a partial sysroot behind that the next run would take as complete.
    partial = f"{root}.partial"
    shutil.rmtree(partial, ignore_errors=True)
    os.makedirs(partial)

    extract(base_url(release), partial, ["./lib", "./usr/include", "./usr/lib", "./usr/libdata"])

    major = release.split(".")[0]
    site = f"https://pkg.freebsd.org/FreeBSD:{major}:amd64/quarterly"
    index = read_index(site)
    for name in with_dependencies(packages, index):
        with tempfile.TemporaryDirectory() as unpacked:
            extract(f"{site}/{index[name]['repopath']}", unpacked, [])
            shutil.copytree(f"{unpacked}/usr/local", f"{partial}/usr/local", dirs_exist_ok=True)
        print(f"freebsd-sysroot: added {name} {index[name]['version']}")

    os.rename(partial, root)


def base_url(release):
    """Returns the URL of a release's base set.

    download.freebsd.org drops a release at its end of life. Its archive host serves no valid
    HTTPS, so a missing release fails with the advice to move on to a supported one.
    """
    url = f"https://download.freebsd.org/releases/amd64/{release}-RELEASE/base.txz"
    try:
        urllib.request.urlopen(urllib.request.Request(url, method="HEAD")).close()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            sys.exit(
                f"freebsd-sysroot: FreeBSD {release} is gone from download.freebsd.org, probably at "
                "its end of life. Set `release` in scripts/freebsd-cross.sh to a supported release."
            )
        raise
    return url


def read_index(site):
    """Reads the package index of a package site, by package name."""
    with tempfile.TemporaryDirectory() as unpacked:
        extract(f"{site}/packagesite.pkg", unpacked, ["packagesite.yaml"])
        with open(f"{unpacked}/packagesite.yaml") as lines:
            entries = (json.loads(line) for line in lines)
            return {entry["name"]: entry for entry in entries}


def with_dependencies(packages, index):
    """Returns the packages and all the packages they depend on, each once."""
    found, pending = [], list(packages)
    while pending:
        name = pending.pop()
        if name not in found:
            found.append(name)
            pending.extend(index[name].get("deps", {}))
    return found


def extract(url, directory, members):
    """Unpacks the archive at `url` into `directory`, only `members` when the list is not empty."""
    # The download goes to a file because `bsdtar` cannot read an HTTPS response as its stdin.
    with tempfile.NamedTemporaryFile() as archive:
        with urllib.request.urlopen(url) as response:
            shutil.copyfileobj(response, archive)
        archive.flush()
        subprocess.run(["bsdtar", "-xf", archive.name, "-C", directory, *members], check=True)


main()
