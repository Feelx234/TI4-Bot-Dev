#!/usr/bin/env python3
"""Xxcha probe analysis (docs/BOT_XXCHA.md).

    analyze.py OLD.jsonl [NEW.jsonl]

One file: outcomes per faction and the Xxcha ability counts. Two files over the same seeds: both,
plus paired per-faction deltas (NEW - OLD) of win share and VP with 95% intervals.
"""
import json, sys, math, statistics as S, collections as C


def load(path):
    games = [json.loads(l) for l in open(path)]
    return {g['seed']: g for g in games if not g['error']}


def ci(xs):
    if len(xs) < 2:
        return (0.0, 0.0)
    m = S.mean(xs)
    h = 1.96 * S.stdev(xs) / math.sqrt(len(xs))
    return (m, h)


def summary(name, games):
    N = len(games)
    print(f"== {name}: {N} games (errors dropped); bot_version {sorted({g.get('bot_version') for g in games})}")
    win = C.Counter(); vp = C.defaultdict(list)
    for g in games:
        for i, f in enumerate(g['factions']):
            win[f] += g['z'][i]; vp[f].append(g['vp'][i])
    for f in sorted(win):
        print(f"  {f:7s} win share {win[f]/N:.3f}  mean VP {S.mean(vp[f]):.2f}")
    print(f"  mean rounds {S.mean(g['round'] for g in games):.2f}")
    log = lambda sub: [e for g in games for e in g['log'] if e['sub'] == sub]
    pa = log('peace_accords_annex')
    dec = sum(1 for e in pa if e['picked'] == 'decline')
    print(f"  Peace Accords: offered {len(pa)/N:.2f}/game, decline rate {dec/max(1,len(pa)):.3f}")
    q = log('quash'); qu = [e for e in q if e['picked'] == 'use']
    print(f"  Quash: offered {len(q)/N:.2f}/game, used {len(qu)/N:.3f}/game ({len(qu)} uses), pool-0 after use {sum(1 for e in qu if e['st'] == 1)}"
          f" ({sum(1 for e in qu if e['st'] == 1)/max(1,len(qu)):.2f} of uses)")
    per_round = C.Counter((g['seed'], e['round']) for g in games for e in g['log'] if e['sub'] == 'quash' and e['picked'] == 'use')
    print(f"  Quash: agenda phases with two or more uses {sum(1 for v in per_round.values() if v >= 2)}")
    hist = C.Counter(sum(1 for e in g['log'] if e['sub'] == 'quash' and e['picked'] == 'use') for g in games)
    print(f"  Quash uses per game histogram {sorted(hist.items())}")
    menus = [e for g in games for e in g['log'] if e['sub'] == 'action_menu' and e['agent_offered']]
    used = [e for e in menus if 'xxchaagent' in e['picked']]
    gifts_auto = sum(1 for e in used if not e['exhausted'])
    rp = log('leader_xxchaagent_ready_planet')
    rival = sum(1 for e in rp if e['picked'] not in {p for p, _, _ in e['exhausted']})
    print(f"  Ggrocuto Rinn: used {len(used)/N:.2f}/game; used with no own planet exhausted (rival readied) {gifts_auto};"
          f" ready asks {len(rp)}, rival planet picked {rival}  -> rival-planet gifts {gifts_auto + rival}")
    ri = log('leader_xxchaagent_remove_infantry')
    own_removed = sum(1 for e in ri if e['picked'] == 'remove')
    print(f"  infantry removal asks {len(ri)}, removed {own_removed}")
    cr = [g.get('commander_round') for g in games]
    un = [r for r in cr if r is not None]
    rounds = C.Counter(un)
    print(f"  Elder Qanoj unlocked in {len(un)}/{N} games ({len(un)/N:.3f}); mean round {S.mean(un) if un else float('nan'):.2f}; by round {sorted(rounds.items())}")
    return win, vp


def paired(old, new):
    seeds = sorted(set(old) & set(new))
    print(f"\n== paired NEW - OLD over {len(seeds)} seeds (95% normal intervals over games)")
    facs = sorted(set(f for g in old.values() for f in g['factions']))
    for f in facs:
        dz, dv = [], []
        for s in seeds:
            a, b = old[s], new[s]
            i, j = a['factions'].index(f), b['factions'].index(f)
            dz.append(b['z'][j] - a['z'][i]); dv.append(b['vp'][j] - a['vp'][i])
        (mz, hz), (mv, hv) = ci(dz), ci(dv)
        print(f"  {f:7s} d win share {mz:+.3f} [{mz-hz:+.3f},{mz+hz:+.3f}]   d VP {mv:+.2f} [{mv-hv:+.2f},{mv+hv:+.2f}]")
    same = sum(1 for s in seeds if old[s]['vp'] == new[s]['vp'])
    print(f"  games with identical final VP {same}/{len(seeds)}")


if __name__ == '__main__':
    old = load(sys.argv[1])
    summary(sys.argv[1], list(old.values()))
    if len(sys.argv) > 2:
        new = load(sys.argv[2])
        summary(sys.argv[2], list(new.values()))
        paired(old, new)
