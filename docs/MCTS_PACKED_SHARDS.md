# Packed game shards (2026-12-13)

The v5d generator writes one directory of ~20 `*.npy.gz` files per game (~265 KB on disk). `diversity/pack_shards.py` turns a finished
game into one file `<dir>.pack` (~80 KB): a zstd-19 frame of the decompressed `.npy` files and `schema.json` (`ti4mcts/shardpack.py`).

## Reading

Shards keep their directory path as their name. `shardpack` resolves it at read time: the directory if present, else `<path>.pack`
(also through a symlink). `data.Shard`, `stream.find_shards`, group shards (`group.json`), the scheduler's snapshot, `held_eval` and the
strong-data listing scripts read both. New generator output stays as directories.

Code that does **not** know packs: every checkout from before this change, and `features_v3/reshard.py`, `shortgames/prep.py` and the Rust
tools. A group shard naming a packed game fails there with FileNotFoundError; a plain directory listing skips packed games **silently**.
Restore the directories first (below) or run such code from a checkout with this change.

## Packing

    pack_shards.py status
    pack_shards.py run [--workers N] [--dry-run]

Hourly cron (marker `# ti4-pack-shards`) with `--min-age-hours 1`. Safety: verify byte for byte before a directory is removed, manifest
`v5d/packed-manifest.jsonl`, stops below 8 GB free, and it protects the games of any alive scheduled run whose `snapshot.json` lacks
`"loader": "pack1"`. A trainer started by hand protects the games its data arguments name; any other process that may read shards blocks
packing. Nothing needs doing when such a run ends: the next cron pass packs its games. Protection only covers **running** processes.

## Rollback to a loader without packs

1. Remove the `# ti4-pack-shards` cron line.
2. `pack_shards.py unpack --all` (needs the space back, ~185 KB per game; stops below 8 GB free) or `unpack NAME...`.
3. Restore the old scheduler cron line (saved in `/root/deploytmp/scheduled-training/crontab-before-packed-shards.txt`).
