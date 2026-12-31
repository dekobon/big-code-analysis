"""Run the local make ci stages on a disposable copy of the working candidate."""

import hashlib
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def git(root, *args, data=None):
    return subprocess.run(
        ["git", "-C", root, *args], input=data, stdout=subprocess.PIPE, check=True
    ).stdout


def require(condition, message):
    if not condition:
        raise ValueError(message)


def private_index(root, dest, head, index):
    # Share only the immutable object database. The copy needs its own HEAD and
    # index: man-page and corpus checks deliberately distinguish these states.
    objects = git(
        root, "rev-parse", "--path-format=absolute", "--git-path", "objects"
    ).rstrip(b"\n")
    fmt = git(root, "rev-parse", "--show-object-format").decode().strip()
    git(dest, "init", "-q", "--template=", f"--object-format={fmt}")
    alternates = dest / ".git/objects/info/alternates"
    alternates.write_bytes(objects + b"\n")
    git(dest, "update-ref", "--no-deref", "HEAD", head.decode().strip())
    git(dest, "update-index", "-z", "--index-info", data=index)


def candidate(root, dest=None, *, boundary=None):
    """Fingerprint actual source bytes, optionally copying them to an empty directory."""
    require(
        Path(os.fsdecode(git(root, "rev-parse", "--show-toplevel").rstrip(b"\n")))
        == root,
        f"not a repository root: {root}",
    )
    head = git(root, "rev-parse", "--verify", "HEAD")
    index = git(root, "ls-files", "--stage", "-z")
    if dest is not None:
        private_index(root, dest, head, index)
    state = {"HEAD revision": head, "Git index": index}
    modules = set()
    paths = set()
    for row in index.split(b"\0")[:-1]:
        fields, name = row.split(b"\t", 1)
        mode, _, stage = fields.split()
        require(stage == b"0", "resolve index conflicts before verification")
        (modules if mode == b"160000" else paths).add(name)
    paths.update(
        git(root, "ls-files", "--others", "--exclude-standard", "-z").split(b"\0")[:-1]
    )
    if boundary is None:
        boundary = root
        # Ignored man pages are inputs to the drift gate too.
        paths.update(
            git(root, "ls-files", "--others", "-z", "--", "man/*.1").split(b"\0")[:-1]
        )

    for raw in sorted(paths):
        name = Path(os.fsdecode(raw))
        src = root / name
        require(src.parent.resolve() == src.parent, f"symlinked parent: {src}")
        if src.is_symlink():
            target = os.readlink(src)
            require(
                not os.path.isabs(target) and src.resolve().is_relative_to(boundary),
                f"cannot isolate external symlink: {src}",
            )
            state[name] = target
        elif src.is_file():
            with src.open("rb") as stream:
                state[name] = (
                    src.stat().st_mode,
                    hashlib.file_digest(stream, "sha256").digest(),
                )
        elif not src.exists() or src.is_dir() and not raw.endswith(b"/"):
            continue
        else:
            raise ValueError(f"unsupported source file: {src}")
        if dest is not None:
            (dest / name).parent.mkdir(exist_ok=True, parents=True)
            # Fresh mtimes force Cargo to reconsider local sources even if an edit
            # preserved the original size and timestamp. Never link source files.
            shutil.copy(src, dest / name, follow_symlinks=False)

    for raw in sorted(modules):
        name = Path(os.fsdecode(raw))
        src = root / name
        require(src.resolve() == src, f"symlinked submodule: {src}")
        if not (src / ".git").exists():
            require(
                root != boundary and (not src.exists() or not any(src.iterdir())),
                f"uninitialized submodule {name}; run make worktree-setup first",
            )
            continue
        child = dest / name if dest is not None else None
        if child is not None:
            child.mkdir(parents=True, exist_ok=True)
        state[name] = candidate(src, child, boundary=boundary)
    return state


def confirm(root, before):
    after = candidate(root)
    for key in before.keys() | after.keys():
        require(
            before.get(key) == after.get(key),
            f"candidate changed during verification: {root / key}",
        )


def stop_group(process):
    # Make can exit before its recipes. Wait for the whole group, including
    # grandchildren that are still using the scratch directory.
    for sig in (signal.SIGTERM, signal.SIGKILL):
        deadline = time.monotonic() + 2
        try:
            os.killpg(process.pid, sig)
            while time.monotonic() < deadline:
                process.poll()
                os.killpg(process.pid, 0)
                time.sleep(0.05)
        except ProcessLookupError:
            return
    raise TimeoutError("verification processes still present after SIGKILL")


def run_stage(dest, make, goal):
    process = subprocess.Popen([make, goal], cwd=dest, start_new_session=True)
    try:
        status = process.wait()
    except (KeyboardInterrupt, SystemExit):
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        try:
            stop_group(process)
        except OSError as exc:
            raise TimeoutError(f"cannot confirm worker exit; retained {dest}") from exc
        raise
    if status:
        raise subprocess.CalledProcessError(status, process.args)


def workspace(root):
    cache_path = os.environ.pop("BCA_VERIFY_CACHE", "")
    if not cache_path:
        return Path(tempfile.mkdtemp(prefix="bca-verify-")).resolve()

    cache = Path(cache_path)
    require(
        cache.is_absolute()
        and cache.resolve() == cache
        and cache.is_dir()
        and not cache.is_relative_to(root)
        and not root.is_relative_to(cache),
        "BCA_VERIFY_CACHE needs a private absolute directory outside the checkout",
    )
    info = cache.stat()
    require(
        info.st_uid == os.getuid() and not info.st_mode & 0o077,
        "verification cache must be owned by you and private (0700)",
    )
    marker = cache / ".bca-verify-v1"
    identity = hashlib.sha256(os.fsencode(root)).hexdigest()
    if not any(cache.iterdir()):
        with marker.open("x", encoding="ascii") as stream:
            stream.write(identity)
    require(
        not marker.is_symlink()
        and marker.is_file()
        and marker.read_text(encoding="ascii") == identity,
        "use an empty verification cache or one initialized by this checkout",
    )
    build = cache / "build"
    require(
        not build.is_symlink(), "verification cache build directory cannot be a symlink"
    )
    # Cargo hashes the workspace path. A stable scratch name permits reuse and
    # exclusive mkdir keeps two runs from sharing a live checkout or build tree.
    dest = cache / "candidate"
    try:
        dest.mkdir(mode=0o700)
    except FileExistsError as exc:
        raise ValueError(
            "verification cache busy or interrupted; use another private directory"
        ) from exc
    os.environ["CARGO_BUILD_BUILD_DIR"] = str(build / "{workspace-path-hash}")
    return dest


def verify(root, make):
    start = time.monotonic()
    dest = workspace(root)
    cleanup = True
    try:
        require(not dest.is_relative_to(root), "TMPDIR must be outside the checkout")
        before = candidate(root, dest)
        confirm(dest, before)
        print(
            f"Verifying working files at {before['HEAD revision'].decode().strip()} in {dest}",
            flush=True,
        )
        run_stage(dest, make, "py-bootstrap")
        run_stage(dest, make, "_ci-all")
        confirm(dest, before)
        confirm(root, before)
    except TimeoutError:
        cleanup = False
        raise
    finally:
        if cleanup:
            shutil.rmtree(dest)
    print(f"Verification completed in {time.monotonic() - start:.1f}s", flush=True)


def interrupted(signum, _frame):
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    for key in list(os.environ):
        if key.startswith("GIT_") or key in {
            "MAKEFLAGS",
            "GNUMAKEFLAGS",
            "MFLAGS",
            "MAKEOVERRIDES",
            "MAKEFILES",
            "CARGO_TARGET_DIR",
            "CARGO_BUILD_TARGET_DIR",
            "CARGO_BUILD_BUILD_DIR",
            "UV_PROJECT_ENVIRONMENT",
            "VIRTUAL_ENV",
            "CONDA_PREFIX",
            "PYTHONPATH",
            "BCA_SINCE",
            "BCA_SELF_SCAN_WORKSPACE",
            "BCA_SELF_SCAN_DRY_RUN",
        }:
            del os.environ[key]
    os.environ.update(
        INSTA_UPDATE="no",
        INSTA_FORCE_PASS="0",
        GIT_OPTIONAL_LOCKS="0",
        BCA_SELF_SCAN_FROM_SOURCE="1",
    )
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    try:
        verify(Path(__file__).resolve().parents[1], sys.argv[1])
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"verify: {error}")
