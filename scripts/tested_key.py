"""Prints a key for the checked-out commit's code: the same key means the
same code, whatever commit it is in.

    python -I scripts/tested_key.py

ci.yml leaves an artifact `tested-<key>` once a pull request's tests pass on
Windows; release.yml looks for the key of what it is about to release, and
runs the tests only if there is none.

Why not compare commits: what lands on main is a new commit (a squash), and
the release adds a "Version x.y.z" commit of its own. So the key is made from
the files, with the workspace's version left out: another pull request's
release raises it while this one waits, and that changes nothing the tests
look at. Any other difference (another pull request's code merged in the
meantime) gives another key, and the release then tests the mix, which nobody
has tested yet.
"""
import hashlib
import re
import subprocess


def git(*args) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def key(read=git) -> str:
    digest = hashlib.sha256()
    # Mode, kind, blob hash and path of every file, in git's fixed order. From
    # the commit and not the disk, so Windows' line endings don't matter.
    for line in read("ls-tree", "-r", "-z", "HEAD").split(b"\0"):
        path = line.partition(b"\t")[2]
        if path == b"Cargo.toml":
            # The first `version = "..."` line is the workspace's (release.yml
            # raises that same line).
            text = re.sub(rb'(?m)^version = "[^"]*"', b"version", read("show", "HEAD:Cargo.toml"), count=1)
            line = b"Cargo.toml " + text
        elif path == b"Cargo.lock":
            # Only the workspace's own crates; a dependency's version counts.
            text = re.sub(rb'(name = "pricer-[a-z]+"\nversion = ")[^"]*', rb"\1", read("show", "HEAD:Cargo.lock"))
            line = b"Cargo.lock " + text
        digest.update(line + b"\0")
    return digest.hexdigest()[:40]


if __name__ == "__main__":
    print(key())
