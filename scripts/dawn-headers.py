#!/usr/bin/env python3
"""Generate the Dawn headers that the `wgpu` feature compiles Skia's Dawn backend against, and
replace the checked-in ones in `skia-bindings/dawn`.

Dawn's generator renders the WebGPU headers from Dawn's `src/dawn/dawn.json` with the Python
package Jinja2, which imports MarkupSafe. Its output does not depend on the platform, so the
headers are generated once per milestone and checked in, instead of in every build (ADR 0003).
Dawn, Jinja2, and MarkupSafe are taken at the revisions that Skia's upstream `DEPS` pins, because
the fork's `DEPS` drops them. The `DEPS` is read at the commit of `chrome/m<MILESTONE>` that the
submodule's checkout is based on, so the headers match the Skia sources that the build compiles,
even after upstream moves the branch on. The Skia submodule must have fetched that branch from its
`upstream` remote.

Usage: dawn-headers.py MILESTONE [path/to/skia]
"""

import io
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

DEFAULT_SKIA_PATH = "skia-bindings/skia"
TARGET_DIR = "skia-bindings/dawn"

# The `DEPS` entries of the three repositories, matched by the end of their repository URL.
PINS = {
    "dawn": re.compile(r"/dawn\.git@([0-9a-f]{40})"),
    "jinja2": re.compile(r"/third_party/jinja2@([0-9a-f]{40})"),
    "markupsafe": re.compile(r"/third_party/markupsafe@([0-9a-f]{40})"),
}

# The Python packages that Dawn's generator imports from the directory that its `--<name>-path`
# argument names.
PYTHON_PACKAGES = ["jinja2", "markupsafe"]

# The paths of the Dawn archive that generation and the checked-in files need.
SOURCE_PATHS = [
    "generator/",
    "src/dawn/dawn.json",
    "src/dawn/dawn_version.json",
    "include/webgpu/",
    "LICENSE",
]

# The generator's targets that produce the generated files of `FILES`.
GENERATOR_TARGETS = "headers,cpp_headers"

# The checked-in files, as origin and path. The path is the same in the origin and in
# `TARGET_DIR`. Dawn's static headers in `include/webgpu` forward to the generated ones in
# `include/dawn`.
FILES = [
    ("source", "include/webgpu/webgpu.h"),
    ("source", "include/webgpu/webgpu_cpp.h"),
    ("source", "include/webgpu/webgpu_enum_class_bitmasks.h"),
    ("source", "LICENSE"),
    ("generated", "include/webgpu/webgpu_cpp_chained_struct.h"),
    ("generated", "include/dawn/webgpu.h"),
    ("generated", "include/dawn/webgpu_cpp.h"),
    ("generated", "include/dawn/dawn_version.h"),
]


def fetch(url, attempts=5):
    # chromium.googlesource.com intermittently answers with 502 or 503, so server errors are retried,
    # and so are timeouts and dropped connections.
    for attempt in range(attempts):
        try:
            with urllib.request.urlopen(url, timeout=120) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            if error.code < 500 or attempt == attempts - 1:
                raise
        except (urllib.error.URLError, OSError):
            if attempt == attempts - 1:
                raise
        time.sleep(2**attempt)


def git(skia_path, *args):
    return subprocess.run(
        ["git", "-C", skia_path, *args],
        check=True,
        # Git's error reaches the terminal, for example when the branch is not fetched.
        stdout=subprocess.PIPE,
        text=True,
    ).stdout.strip()


def pins(skia_path, milestone):
    """Return the revision of each name of `PINS` in the upstream `DEPS` that the checkout of
    `milestone` is based on."""
    base = git(skia_path, "merge-base", "HEAD", f"upstream/chrome/m{milestone}")
    deps = git(skia_path, "show", f"{base}:DEPS")
    revisions = {}
    for name, pattern in PINS.items():
        match = pattern.search(deps)
        if match is None:
            sys.exit(f"{base}:DEPS pins no revision of {name}")
        revisions[name] = match.group(1)
    return revisions


def unpack(archive, root, include, target):
    """Unpack the files below `root` of a gzipped tar `archive` that `include` selects into
    `target`, with `root` removed from their paths."""
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as tar:
        members = []
        for member in tar.getmembers():
            if not member.isfile() or not member.name.startswith(root):
                continue
            member.name = member.name[len(root) :]
            if include(member.name):
                members.append(member)
        # The `data` filter refuses members that would leave `target`, such as ones with `..`.
        tar.extractall(target, members=members, filter="data")


def run_generator(python_args, common_args, args):
    subprocess.run([sys.executable, *python_args, *common_args, *args], check=True)


def generate(source_dir, revision, packages_dir, out):
    """Run Dawn's generator for the C header and the C++ wrapper, and Dawn's version generator
    for the version header that the C header includes."""
    generator = os.path.join(source_dir, "generator")
    common_args = ["--template-dir", os.path.join(generator, "templates"), "--output-dir", out]
    for name in PYTHON_PACKAGES:
        common_args += [f"--{name}-path", os.path.join(packages_dir, name)]

    run_generator(
        [os.path.join(generator, "dawn_json_generator.py")],
        common_args,
        [
            "--dawn-json",
            os.path.join(source_dir, "src/dawn/dawn.json"),
            "--targets",
            GENERATOR_TARGETS,
        ],
    )

    # The version generator reads the Dawn revision from git, unless a version file names it.
    # The archive is no git checkout.
    version_file = os.path.join(out, "dawn-version.txt")
    with open(version_file, "w") as f:
        f.write(revision)
    run_generator(
        [os.path.join(generator, "dawn_version_generator.py"), "gen"],
        common_args,
        [
            "--dawn-dir",
            source_dir,
            "--version-json",
            os.path.join(source_dir, "src/dawn/dawn_version.json"),
            "--version-file",
            version_file,
        ],
    )


def assemble(source_dir, generated_dir, target):
    """Replace `target` with the `FILES` from the Dawn source and the generator output.

    All files are read before `target` is removed, so a file that a new Dawn revision no longer
    produces leaves the checked-in headers intact.
    """
    origins = {"source": source_dir, "generated": generated_dir}
    contents = []
    for origin, path in FILES:
        with open(os.path.join(origins[origin], path), "rb") as f:
            # The generator writes in text mode, which uses CRLF on Windows. The checked-in files
            # keep LF, so that the platform that generates them does not show up in their diff.
            contents.append((path, f.read().replace(b"\r\n", b"\n")))

    shutil.rmtree(target, ignore_errors=True)
    for path, content in contents:
        destination = os.path.join(target, path)
        os.makedirs(os.path.dirname(destination), exist_ok=True)
        with open(destination, "wb") as f:
            f.write(content)


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    # The archives are unpacked with the `data` filter, which Python 3.12 introduced.
    if not hasattr(tarfile, "data_filter"):
        sys.exit("dawn-headers.py needs Python 3.12 or newer.")
    milestone = sys.argv[1]
    skia_path = sys.argv[2] if len(sys.argv) == 3 else DEFAULT_SKIA_PATH
    revisions = pins(skia_path, milestone)

    with tempfile.TemporaryDirectory() as work:
        source_dir = os.path.join(work, "dawn")
        dawn = revisions["dawn"]
        print(f"Downloading Dawn {dawn}")
        unpack(
            fetch(f"https://codeload.github.com/google/dawn/tar.gz/{dawn}"),
            # GitHub names the root directory of the archive `<repository>-<revision>`.
            f"dawn-{dawn}/",
            lambda path: any(path.startswith(p) for p in SOURCE_PATHS),
            source_dir,
        )

        packages_dir = os.path.join(work, "python")
        for name in PYTHON_PACKAGES:
            revision = revisions[name]
            print(f"Downloading {name} {revision}")
            unpack(
                fetch(
                    "https://chromium.googlesource.com/chromium/src/third_party/"
                    f"{name}/+archive/{revision}.tar.gz"
                ),
                # Gitiles archives have no root directory.
                "",
                lambda _: True,
                os.path.join(packages_dir, name),
            )

        generated_dir = os.path.join(work, "generated")
        generate(source_dir, dawn, packages_dir, generated_dir)
        assemble(source_dir, generated_dir, TARGET_DIR)

    print(f"Generated {TARGET_DIR} for m{milestone}:")
    for name, revision in revisions.items():
        print(f"  {name} {revision}")


if __name__ == "__main__":
    main()
