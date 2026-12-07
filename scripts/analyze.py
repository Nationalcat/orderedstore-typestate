#!/usr/bin/env python3
"""彙整 CSV：每個寫法的失敗次數、失敗率、Wilson 95% CI，並與 OrderedStore 做 Fisher exact test。
用法：python3 analyze.py results.csv [--by tag|mode]
"""
import csv, math, sys
from collections import defaultdict

def wilson(k, n, z=1.96):
    if n == 0: return (0.0, 0.0)
    p = k / n; d = 1 + z*z/n
    c = (p + z*z/(2*n)) / d; h = z*math.sqrt(p*(1-p)/n + z*z/(4*n*n)) / d
    return max(0, c-h), min(1, c+h)

def fisher_two_sided(a, b, c, d):
    # 2x2 表 [[a,b],[c,d]]
    n1, n2, m1, N = a+b, c+d, a+c, a+b+c+d
    def p(x):
        return math.comb(n1, x)*math.comb(n2, m1-x)/math.comb(N, m1)
    p0 = p(a)
    lo, hi = max(0, m1-n2), min(n1, m1)
    return min(1.0, sum(p(x) for x in range(lo, hi+1) if p(x) <= p0*(1+1e-9)))

def main():
    path = sys.argv[1]
    by = sys.argv[sys.argv.index('--by')+1] if '--by' in sys.argv else None
    rows = list(csv.DictReader(open(path)))
    groups = defaultdict(lambda: defaultdict(lambda: [0, 0, defaultdict(int)]))
    for r in rows:
        g = r.get(by, 'all') if by else 'all'
        s = groups[g][r['variant']]
        s[1] += 1
        if r['status'] != 'OK':
            s[0] += 1; s[2][r['status']] += 1
    for g, vs in groups.items():
        print(f"\n== {by or ''} {g} ==")
        print(f"{'variant':28s} {'fail/n':>9s} {'rate':>7s} {'95% CI':>17s} {'p vs ordered':>12s}  statuses")
        for v, (k, n, st) in vs.items():
            ref = 'l2_orderedstore' if v.startswith('l') else 'b4_orderedstore'
            rk, rn = vs.get(ref, [0, 0])[:2]
            pv = fisher_two_sided(k, n-k, rk, rn-rk) if v != ref and rn else float('nan')
            lo, hi = wilson(k, n)
            print(f"{v:28s} {k:>4d}/{n:<4d} {k/n:7.1%} [{lo:6.1%},{hi:6.1%}] {pv:12.3g}  {dict(st)}")

if __name__ == '__main__':
    main()
