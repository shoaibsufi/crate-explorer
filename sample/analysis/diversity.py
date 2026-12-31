"""Shannon diversity for each pool."""
import csv
import math
from collections import defaultdict


def shannon(counts):
    total = sum(counts)
    return -sum(c / total * math.log(c / total) for c in counts if c)


def by_site(path):
    sites = defaultdict(list)
    with open(path) as f:
        for row in csv.DictReader(f):
            sites[row["site"]].append(int(row["count"]))
    return {s: shannon(c) for s, c in sites.items()}
