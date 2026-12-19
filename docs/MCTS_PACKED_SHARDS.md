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

## As rolled out (2026-12-13)

Scheduler and packer cron lines run from `.claude/worktrees/packed-shard-format-1` (detached at this branch; only `tools/`, `docs/` and the
top-level files are checked out, to save disk). The netpool cron lines are unchanged (they read no shards).

Measured on 2,000 games (real trainer, 1 thread, same seed, loss identical in all four): directories 264.6 KB on disk per game, 1169
records/s; uncompressed container of the `.gz` files 200.7 KB, 1188; zstd-19 80.5 KB, 1213; xz-6 80.9 KB, 1189.

## Checkpoints and resume of scheduled runs (2026-12-13)

The scheduler trains with `--ckpt-minutes 10 --resume`: a checkpoint (~2 MB, the last two, fsynced) in `<run>/net/`, deleted when the net is
written. A run is in flight from its start until it ends ok (`scheduled-training/inflight/<name>.json`, plus a flock that the runner and its
children hold). The hourly tick resumes an in-flight run nobody holds (kill, crash, reboot): same snapshot, counts, bench block and init,
training from the newest readable checkpoint; a finished stage is not repeated. After 3 resumes in a row without progress (12 in all) it gives
up and keeps the checkpoints. A plain `kill` is therefore **not** a stop: use `sched.py abandon NAME` (one run) or `sched.py stop` (all).
