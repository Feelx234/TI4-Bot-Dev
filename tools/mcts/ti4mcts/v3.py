"""Feature version 3 on the trainer side (docs/MCTS_FEATURES_V3.md): the feature groups, the column masks of the ablations, the warm start.

A v3 record is the v2 record with columns appended to the system, seat, objective and global blocks (the option block is unchanged), so

* a v2 net becomes a v3 net by appending zero input columns (`expand_state`): its outputs on v3 records are exactly its v2 outputs;
* a group ablation multiplies the group's columns by 0 in every batch (`TI4_DROP_GROUPS=resource,distances_tempo`), which is the net that
  never saw the group (the weights of a column that is always 0 get no gradient).
"""
from __future__ import annotations

import os
import re

import numpy as np
import torch

from .schema import Schema

#: Widths of the version-2 blocks (the v3 columns come after them).
V2_WIDTH = {"sys": 112, "seat": 156, "obj": 18, "glob": 23}

GROUPS = {
    # production windows: the dry-run block per system, the best dock system and the Warfare (home) window per seat, who holds Warfare
    "production_potential": r"^(pp_|warfare_)",
    # fleet strength sums, Lanchester ratios, space cannon, soft ship / ground counts, the rivals' ships within two hops
    "strength_reach": r"(space_hits|space_hp|ground_hits|ground_hp|lanchester|^cannon_|^fleet_hits|^fleet_hp|_movable$|ln_ships|ln_ground)",
    # absolute gaps, thresholds, bought flags, objectives served by a system, stage counts
    "objective_deficit": r"^(gap_|threshold|bought|serves_objective|stage1_revealed|stage2_revealed)",
    # hop distances, tempo (seats passed, best rival VP and the gap), leader state
    "distances_tempo": r"^(hops_|seats_passed|best_rival_vp|vp_gap_to_best_rival|agent_|commander_|hero_)",
    # the resource block: ready / exhausted money, spendable, soft trade goods, tokens, capacity, supply, production, planet worth
    "resource": r"^(ready_|exhausted_|spendable_|ln_trade_goods|planets_ready|planets_exhausted|tokens_total|supply_|production_|docks|best_planet_worth|free_worth)|(_capacity_free|_supply_over|_production)$",
}


def _group_of(name: str) -> str | None:
    bare = re.sub(r"^p\d_", "", name)
    for g, rx in GROUPS.items():
        if re.search(rx, name) or re.search(rx, bare):
            return g
    return None


def v3_columns(schema: Schema) -> dict[str, list[tuple[str, int, str]]]:
    """group -> [(block, column, name)] over the columns the schema has beyond version 2 (`_unassigned`: in no group)."""
    out: dict[str, list] = {g: [] for g in GROUPS}
    out["_unassigned"] = []
    for block, w2 in V2_WIDTH.items():
        for i, n in enumerate(schema.names.get(block, [])):
            if i >= w2:
                out[_group_of(n) or "_unassigned"].append((block, i, n))
    return out


def keep_masks(schema: Schema, drop: list[str]) -> dict[str, np.ndarray]:
    """The 0/1 column vectors per block that remove the groups `drop` (`"all"`: every v3 column, i.e. the v2 net)."""
    cols = v3_columns(schema)
    width = {"sys": schema.fs, "seat": schema.fp, "obj": schema.fo, "glob": schema.fg}
    keep = {b: np.ones(w, np.float32) for b, w in width.items()}
    for g in drop:
        for gg, items in cols.items():
            if g == "all" or g == gg:
                for block, i, _ in items:
                    keep[block][i] = 0.0
    return keep


def apply_env(schema: Schema) -> None:
    """`TI4_DROP_GROUPS` (comma list of group names or `all`): mask the columns in every batch from now on."""
    from . import data

    drop = [g for g in os.environ.get("TI4_DROP_GROUPS", "").split(",") if g]
    if drop and data.COLUMN_KEEP is None and schema.feature_version >= 3:
        data.set_column_keep(keep_masks(schema, drop))


def expand_state(state: dict, old: Schema, new: Schema) -> dict:
    """The state dict of a v2 net as the state dict of the v3 net of the same shape: zero columns for the new inputs."""
    out = dict(state)

    def widen(name: str, n_old: int, n_new: int):
        w = state[name]
        add = torch.zeros(w.shape[0], n_new - n_old, dtype=w.dtype)
        # [block columns, embedding columns]: the new columns go between
        out[name] = torch.cat([w[:, :n_old], add, w[:, n_old:]], dim=1)

    widen("sys_in.weight", old.fs, new.fs)
    widen("seat_in.weight", old.fp, new.fp)
    widen("obj_in.weight", old.fo, new.fo)
    widen("glob_in.weight", old.fg, new.fg)
    assert old.fa == new.fa, "the option columns are those of version 2"
    return out
