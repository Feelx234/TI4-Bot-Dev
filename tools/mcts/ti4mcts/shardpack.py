"""Packed shards (docs/MCTS_PACKED_SHARDS.md): one file `<shard dir>.pack` in place of a shard directory of ~20 small `*.npy.gz` files.

A shard is named by its directory path whether it is stored as that directory or packed. Readers resolve at read time: the directory if
present, else `<path>.pack` (for a symlink to a packed directory: `<target>.pack`). Lists of shards (`entries`) give directory paths for both.

File: zstd frame (with checksum) of `MAGIC, u32 header length, JSON [[member, length], ...], member bytes`. Members are the files of the
directory; a `name.npy.gz` is stored decompressed as `name.npy` (byte for byte the content of the gzip stream). The reader also takes an xz
frame or the bare container, and `.gz` members (benchmark variants).
"""

from __future__ import annotations

import functools
import gzip
import io
import json
import lzma
import os
import struct
from pathlib import Path

import numpy as np

SUFFIX = ".pack"
MAGIC = b"TI4PACK1"
ZSTD_MAGIC = b"\x28\xb5\x2f\xfd"
XZ_MAGIC = b"\xfd7zXZ\x00"
LEVEL = 19


def _zstd():
    from compression import zstd   # Python >= 3.14 (the trainer venv)

    return zstd


def encode(members: list[tuple[str, bytes]], codec: str = "zstd", level: int = LEVEL) -> bytes:
    head = json.dumps([[n, len(b)] for n, b in members], separators=(",", ":")).encode()
    raw = b"".join([MAGIC, struct.pack("<I", len(head)), head] + [b for _, b in members])
    if codec == "zstd":
        z = _zstd()
        return z.compress(raw, options={z.CompressionParameter.compression_level: level, z.CompressionParameter.checksum_flag: 1})
    if codec == "xz":
        return lzma.compress(raw, preset=6)
    if codec == "none":
        return raw
    raise ValueError(f"codec {codec}")


def decode(data: bytes) -> dict[str, memoryview]:
    if data.startswith(ZSTD_MAGIC):
        data = _zstd().decompress(data)
    elif data.startswith(XZ_MAGIC):
        data = lzma.decompress(data)
    if not data.startswith(MAGIC):
        raise ValueError("not a packed shard")
    n = struct.unpack_from("<I", data, len(MAGIC))[0]
    pos = len(MAGIC) + 4
    head = json.loads(data[pos:pos + n])
    pos += n
    view, out = memoryview(data), {}
    for name, length in head:
        out[name] = view[pos:pos + length]
        if len(out[name]) != length:
            raise ValueError("truncated packed shard")
        pos += length
    if pos != len(data):
        raise ValueError("trailing bytes in a packed shard")
    return out


def pack_file(root: str | os.PathLike) -> str | None:
    """The packed file that stands for the shard directory `root`, else None (also None while the directory itself exists)."""
    root = os.fspath(root)
    if os.path.isdir(root):
        return None
    p = root + SUFFIX
    if os.path.isfile(p):
        return p
    real = os.path.realpath(root)
    if real != os.path.abspath(root) and os.path.isfile(real + SUFFIX):
        return real + SUFFIX
    return None


@functools.lru_cache(maxsize=4)
def _cached(path: str, mtime_ns: int, size: int) -> dict[str, memoryview]:
    with open(path, "rb") as f:
        return decode(f.read())


def members(path: str) -> dict[str, memoryview]:
    st = os.stat(path)
    return _cached(path, st.st_mtime_ns, st.st_size)


def is_shard(root: str | os.PathLike) -> bool:
    r = os.fspath(root)
    return os.path.exists(f"{r}/schema.json") or os.path.exists(f"{r}/group.json") or pack_file(r) is not None


def entries(directory: str | os.PathLike) -> list[str]:
    """Sorted names under `directory`, a packed shard under its directory name. Dot names (the packer's temporaries) are left out."""
    names = set()
    for n in os.listdir(directory):
        if not n.startswith("."):
            names.add(n[:-len(SUFFIX)] if n.endswith(SUFFIX) else n)
    return sorted(names)


def read_bytes(root: str | os.PathLike, name: str) -> bytes:
    """The content of the plain file `name` of a shard (schema.json)."""
    r = os.fspath(root)
    try:
        with open(f"{r}/{name}", "rb") as f:
            return f.read()
    except (FileNotFoundError, NotADirectoryError):
        p = pack_file(r)
        if p is None:
            raise
        m = members(p)
        if name not in m:
            raise
        return bytes(m[name])


def has_array(path_base: str | os.PathLike) -> bool:
    base = os.fspath(path_base)
    if os.path.exists(base + ".npy") or os.path.exists(base + ".npy.gz"):
        return True
    root, name = os.path.split(base)
    p = pack_file(root)
    if p is None:
        return False
    m = members(p)
    return name + ".npy" in m or name + ".npy.gz" in m


def read_array(path_base: str | os.PathLike) -> np.ndarray:
    """`name.npy` (memory-mapped), `name.npy.gz`, or the member of the packed shard."""
    base = os.fspath(path_base)
    try:
        if os.path.exists(base + ".npy"):
            return np.load(base + ".npy", mmap_mode="r")
        with gzip.open(base + ".npy.gz", "rb") as f:
            return np.lib.format.read_array(f)
    except (FileNotFoundError, NotADirectoryError):
        root, name = os.path.split(base)
        p = pack_file(root)
        if p is None:
            raise
        m = members(p)
        if name + ".npy" in m:
            data = m[name + ".npy"]
        elif name + ".npy.gz" in m:
            data = gzip.decompress(m[name + ".npy.gz"])
        else:
            raise
        return np.lib.format.read_array(io.BytesIO(data))


def mtime(root: str | os.PathLike) -> float:
    """Modification time of the shard: the directory's, or the packed file's (the packer copies the directory's)."""
    r = os.fspath(root)
    try:
        return os.stat(r).st_mtime
    except (FileNotFoundError, NotADirectoryError):
        p = pack_file(r)
        if p is None:
            raise
        return os.stat(p).st_mtime


def schema_path_exists(root: str | os.PathLike) -> bool:
    r = os.fspath(root)
    return os.path.exists(f"{r}/schema.json") or pack_file(r) is not None


def shard_dirs(directory: str | os.PathLike) -> list[str]:
    """Names of the recorded game shards (directory or packed) under a generator's `shards/`, sorted."""
    d = os.fspath(directory)
    return [n for n in entries(d) if n.startswith("s") and schema_path_exists(Path(d) / n)]
