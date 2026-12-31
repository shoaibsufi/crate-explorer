#!/usr/bin/env python3
"""Writes the sample crate that the app opens with, as a folder and as assets/sample.crate.zip.

The survey, the people and the numbers are invented. The identifiers for licences, formats,
articles and Josiah Carberry (ORCID's own fictional researcher) are real.
"""
import json, math, random, shutil, zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
OUT = HERE / "sample"
random.seed(7)
shutil.rmtree(OUT, ignore_errors=True)

SPEC = "https://w3id.org/ro/crate/1.2"
CRATE = {"@id": "https://w3id.org/ro/crate"}
CC_BY = "https://creativecommons.org/licenses/by/4.0/"
CC0 = "https://creativecommons.org/publicdomain/zero/1.0/"
APACHE = "https://spdx.org/licenses/Apache-2.0"
JOSIAH = "https://orcid.org/0000-0002-1825-0097"
AMINA = "https://example.org/people/amina-okafor"
LEN = "https://example.org/people/len-hartley"
SOFIA = "https://example.org/people/sofia-marchetti"
STATION = "https://example.org/organisations/shoreline-field-station"
SHORELINE = "https://example.org/places/north-shore"
BROWN = "https://ror.org/05gq02987"
CSV = "https://www.nationalarchives.gov.uk/PRONOM/x-fmt/18"
PAPER = "https://doi.org/10.3233/DS-210053"
FAIR = "https://doi.org/10.1038/sdata.2016.18"
PYTHON = "https://www.python.org/"


def ref(*ids):
    out = [{"@id": i} for i in ids]
    return out[0] if len(out) == 1 else out


PEOPLE = {
    JOSIAH: {"@id": JOSIAH, "@type": "Person", "name": "Josiah Carberry", "affiliation": ref(BROWN),
             "description": "ORCID's own fictional researcher, used here as an example."},
    AMINA: {"@id": AMINA, "@type": "Person", "name": "Amina Okafor", "affiliation": ref(STATION),
            "jobTitle": "Marine ecologist"},
    LEN: {"@id": LEN, "@type": "Person", "name": "Len Hartley", "affiliation": ref(STATION),
          "jobTitle": "Field technician"},
    SOFIA: {"@id": SOFIA, "@type": "Person", "name": "Sofia Marchetti", "affiliation": ref(BROWN),
            "jobTitle": "Data scientist"},
    BROWN: {"@id": BROWN, "@type": "Organization", "name": "Brown University", "url": "https://www.brown.edu/"},
    STATION: {"@id": STATION, "@type": "Organization", "name": "Shoreline Field Station",
              "location": ref(SHORELINE)},
}
THINGS = {
    CC_BY: {"@id": CC_BY, "@type": "CreativeWork", "name": "CC BY 4.0",
            "description": "Creative Commons Attribution 4.0 International"},
    CC0: {"@id": CC0, "@type": "CreativeWork", "name": "CC0 1.0",
          "description": "Creative Commons public domain dedication"},
    APACHE: {"@id": APACHE, "@type": "CreativeWork", "name": "Apache 2.0", "description": "Apache License 2.0"},
    CSV: {"@id": CSV, "@type": "WebPage", "name": "Comma Separated Values"},
    PAPER: {"@id": PAPER, "@type": "ScholarlyArticle", "name": "Packaging research artefacts with RO-Crate",
            "datePublished": "2022"},
    FAIR: {"@id": FAIR, "@type": "ScholarlyArticle",
           "name": "The FAIR Guiding Principles for scientific data management and stewardship",
           "datePublished": "2016"},
    PYTHON: {"@id": PYTHON, "@type": ["ComputerLanguage", "SoftwareApplication"], "name": "Python",
             "version": "3.13", "url": PYTHON},
}


def descriptor(*profiles):
    return {"@id": "ro-crate-metadata.json", "@type": "CreativeWork", "about": ref("./"),
            "conformsTo": ref(SPEC, *profiles)}


def write(path, text):
    p = OUT / path
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)


def crate(folder, graph, uses):
    graph = graph + [({**PEOPLE, **THINGS})[u] for u in uses]
    doc = {"@context": f"{SPEC}/context", "@graph": graph}
    write(f"{folder}ro-crate-metadata.json", json.dumps(doc, indent=2, ensure_ascii=False) + "\n")


def csv(path, header, rows):
    write(path, "\n".join([header] + [",".join(map(str, r)) for r in rows]) + "\n")


def file(id, name, desc, author=None, fmt=("text/csv", CSV), **more):
    e = {"@id": id, "@type": "File", "name": name, "description": desc}
    if fmt:
        e["encodingFormat"] = [fmt[0], ref(fmt[1])] if isinstance(fmt, tuple) else fmt
    if author:
        e["author"] = ref(author)
    return {**e, **more}


SHORELINE_PLACE = {"@id": SHORELINE, "@type": "Place", "name": "North shore",
         "description": "An invented stretch of coast."}
SPECIES = ["beadlet anemone", "common limpet", "shore crab", "dog whelk", "acorn barnacle", "blenny"]
SITES = [f"P{n:02}" for n in range(1, 13)]

# --- Files in the outer crate -------------------------------------------------------------------
write("README.md", "# Rock pool survey\n\nSample data for trying out Crate Explorer. The survey is invented.\n\n"
      "- `survey` holds the counts from each visit\n- `environment` holds the sensor readings\n"
      "- `analysis` is a crate of its own, with another crate inside it\n- `field-notes` is a crate of its own\n")
csv("survey/sites.csv", "site,lat,lon,depth_cm", [
    (s, round(54.48 + random.random() / 50, 5), round(-0.61 + random.random() / 50, 5), random.randint(8, 70))
    for s in SITES])
for season, scale in [("spring", 6), ("summer", 11), ("autumn", 8)]:
    csv(f"survey/counts-{season}.csv", "site,species,count", [
        (s, sp, max(0, int(random.gauss(scale, scale / 2)))) for s in SITES for sp in SPECIES])
csv("survey/counts-draft-old.csv", "site,species,count", [(s, "unknown", 0) for s in SITES])


def pool_svg(n):
    r = random.Random(n)
    dots = "".join(
        f'<circle cx="{r.randint(30, 170)}" cy="{r.randint(30, 90)}" r="{r.randint(3, 11)}" fill="{c}"/>'
        for c in r.choices(["#d9694f", "#e8c26a", "#5fa777", "#d8e2dc"], k=9))
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120"><rect width="200" height="120" '
            f'fill="#5b5146"/><ellipse cx="100" cy="60" rx="88" ry="48" fill="#2b6f77"/>{dots}</svg>\n')


for n in range(1, 9):
    write(f"survey/photos/pool-{n:02}.svg", pool_svg(n))
hours = range(0, 24 * 14)
csv("environment/temperature.csv", "hour,celsius",
    [(h, round(11 + 3 * math.sin(h / 24 * math.tau) + random.gauss(0, 0.3), 2)) for h in hours])
csv("environment/salinity.csv", "hour,psu",
    [(h, round(34 + 0.8 * math.sin(h / 12.4 * math.tau) + random.gauss(0, 0.1), 2)) for h in hours])
write("environment/tides.json", json.dumps(
    [{"day": d, "high_m": round(4.6 + math.sin(d / 7) * 0.9, 2), "low_m": round(0.9 - math.sin(d / 7) * 0.5, 2)}
     for d in range(14)], indent=1) + "\n")

photos = [f"survey/photos/pool-{n:02}.svg" for n in range(1, 9)]
crate("", [
    descriptor(),
    {"@id": "./", "@type": "Dataset", "name": "Rock pool survey",
     "description": "A sample crate for trying out Crate Explorer. It holds an invented survey of life in twelve "
                    "rock pools, with sensor readings, a workflow run and field notes.",
     "datePublished": "2026-12-30", "license": ref(CC_BY), "author": ref(JOSIAH, AMINA, LEN),
     "publisher": ref(STATION), "contentLocation": ref(SHORELINE), "citation": ref(PAPER, FAIR),
     "keywords": "rock pools, sample data, biodiversity",
     "hasPart": ref("README.md", "survey/", "environment/", "analysis/", "field-notes/")},
    file("README.md", "Read me", "What is in this crate.", AMINA, "text/markdown"),
    {"@id": "survey/", "@type": "Dataset", "name": "Survey counts",
     "description": "Counts of six species in twelve pools over three seasons.", "author": ref(AMINA, LEN),
     "variableMeasured": ref("#count"),
     "hasPart": ref("survey/sites.csv", "survey/counts-spring.csv", "survey/counts-summer.csv",
                    "survey/counts-autumn.csv", "survey/photos/")},
    file("survey/sites.csv", "Pool sites", "Position and depth of each pool.", LEN),
    file("survey/counts-spring.csv", "Spring counts", "Counts from the April visit.", AMINA),
    file("survey/counts-summer.csv", "Summer counts", "Counts from the July visit.", AMINA),
    file("survey/counts-autumn.csv", "Autumn counts", "Counts from the October visit.", LEN),
    {"@id": "survey/photos/", "@type": "Dataset", "name": "Pool photos",
     "description": "One drawing for each of the first eight pools.", "author": ref(LEN), "license": ref(CC0),
     "hasPart": ref(*photos)},
    *[file(p, f"Pool {i + 1}", f"Pool {i + 1} seen from above.", LEN, "image/svg+xml", license=ref(CC0))
      for i, p in enumerate(photos)],
    {"@id": "environment/", "@type": "Dataset", "name": "Sensor readings",
     "description": "Two weeks of hourly readings from one pool.", "author": ref(LEN),
     "hasPart": ref("environment/temperature.csv", "environment/salinity.csv", "environment/tides.json",
                    "environment/ph.csv")},
    file("environment/temperature.csv", "Water temperature", "Hourly, in degrees Celsius.", LEN),
    file("environment/salinity.csv", "Salinity", "Hourly, in practical salinity units.", LEN),
    file("environment/tides.json", "Tide heights", "High and low water for each day.", LEN, "application/json"),
    file("environment/ph.csv", "Acidity", "Described here but left out on purpose, so you can see how a missing "
         "file looks.", LEN),
    {"@id": "analysis/", "@type": "Dataset", "name": "Diversity analysis", "conformsTo": CRATE,
     "description": "A crate of its own that holds a workflow, one run of it and the results."},
    {"@id": "field-notes/", "@type": "Dataset", "name": "Field notes", "conformsTo": CRATE,
     "description": "A crate of its own that holds the protocol and the diary."},
    SHORELINE_PLACE,
    {"@id": "#count", "@type": "PropertyValue", "name": "count", "description": "Animals seen in one minute"},
], [JOSIAH, AMINA, LEN, BROWN, STATION, CC_BY, CC0, CSV, PAPER, FAIR])

# --- analysis/ ----------------------------------------------------------------------------------
write("analysis/diversity.py", '"""Shannon diversity for each pool."""\nimport csv\nimport math\n'
      "from collections import defaultdict\n\n\ndef shannon(counts):\n    total = sum(counts)\n"
      "    return -sum(c / total * math.log(c / total) for c in counts if c)\n\n\n"
      "def by_site(path):\n    sites = defaultdict(list)\n    with open(path) as f:\n"
      "        for row in csv.DictReader(f):\n            sites[row[\"site\"]].append(int(row[\"count\"]))\n"
      "    return {s: shannon(c) for s, c in sites.items()}\n")
write("analysis/requirements.txt", "matplotlib>=3.9\n")
csv("analysis/results/diversity.csv", "site,shannon", [(s, round(1.1 + random.random() * 0.6, 3)) for s in SITES])
bars = "".join(f'<rect x="{12 + i * 15}" y="{100 - h}" width="11" height="{h}" fill="#e8c26a"/>'
               for i, h in enumerate(random.randint(30, 85) for _ in SITES))
write("analysis/results/diversity.svg",
      f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 110">{bars}</svg>\n')
write("analysis/results/run.log", "read 72 rows\nwrote diversity.csv\nwrote diversity.svg\n")
RUN = "https://w3id.org/ro/wfrun/process/0.5"
crate("analysis/", [
    descriptor(),
    {"@id": "./", "@type": "Dataset", "name": "Diversity analysis",
     "description": "Calculates Shannon diversity for each pool from the survey counts.",
     "datePublished": "2026-12-30", "license": ref(APACHE), "author": ref(SOFIA, JOSIAH), "conformsTo": ref(RUN),
     "mentions": ref("#run-1"),
     "hasPart": ref("diversity.py", "requirements.txt", "results/", "model/")},
    {"@id": "diversity.py", "@type": ["File", "SoftwareSourceCode"], "name": "diversity.py",
     "description": "The script that was run.", "author": ref(SOFIA), "programmingLanguage": ref(PYTHON),
     "encodingFormat": "text/x-python"},
    file("requirements.txt", "requirements.txt", "Python packages needed by the script.", SOFIA, "text/plain"),
    {"@id": "results/", "@type": "Dataset", "name": "Results", "description": "What the run produced.",
     "hasPart": ref("results/diversity.csv", "results/diversity.svg", "results/run.log")},
    file("results/diversity.csv", "Diversity by pool", "One value for each pool."),
    file("results/diversity.svg", "Diversity chart", "The same values as a chart.", fmt="image/svg+xml"),
    file("results/run.log", "Run log", "What the script printed.", fmt="text/plain"),
    {"@id": "#run-1", "@type": "CreateAction", "name": "Run of diversity.py", "endTime": "2026-12-30T09:00:00Z",
     "instrument": ref("diversity.py"), "agent": ref(SOFIA), "object": ref("#threshold"),
     "result": ref("results/diversity.csv", "results/diversity.svg", "results/run.log")},
    {"@id": "#threshold", "@type": "PropertyValue", "name": "threshold", "value": 1},
    {"@id": "model/", "@type": "Dataset", "name": "Prediction model", "conformsTo": CRATE,
     "description": "A crate inside a crate inside a crate."},
    {"@id": RUN, "@type": ["CreativeWork", "Profile"], "name": "Process Run Crate", "version": "0.5"},
], [SOFIA, JOSIAH, BROWN, APACHE, PYTHON, CSV])

# --- analysis/model/ ----------------------------------------------------------------------------
csv("analysis/model/training.csv", "temperature,salinity,shannon",
    [(round(random.gauss(11, 2), 2), round(random.gauss(34, 0.5), 2), round(1.1 + random.random() * 0.6, 3))
     for _ in range(60)])
write("analysis/model/weights.json", json.dumps({"temperature": 0.041, "salinity": -0.013, "bias": 1.02}) + "\n")
write("analysis/model/model-card.md", "# Prediction model\n\nPredicts diversity from temperature and salinity. "
      "Invented for the sample crate.\n")
crate("analysis/model/", [
    descriptor(),
    {"@id": "./", "@type": "Dataset", "name": "Prediction model",
     "description": "Predicts diversity from temperature and salinity.", "datePublished": "2026-12-30",
     "license": ref(CC_BY), "author": ref(SOFIA), "citation": ref(FAIR),
     "hasPart": ref("training.csv", "weights.json", "model-card.md")},
    file("training.csv", "Training data", "Sixty invented rows.", SOFIA),
    file("weights.json", "Weights", "The fitted numbers.", SOFIA, "application/json"),
    file("model-card.md", "Model card", "What the model is for.", SOFIA, "text/markdown"),
], [SOFIA, BROWN, CC_BY, FAIR, CSV])

# --- field-notes/ -------------------------------------------------------------------------------
write("field-notes/protocol.md", "# Protocol\n\n1. Stand still for one minute.\n2. Count what you can see.\n"
      "3. Measure the depth at the middle.\n")
for m, note in [("04", "Cold and clear."), ("07", "Low water at noon."), ("10", "Two pools filled with sand.")]:
    write(f"field-notes/diary/2026-{m}.md", f"# Visit in month {m}\n\n{note}\n")
crate("field-notes/", [
    descriptor(),
    {"@id": "./", "@type": "Dataset", "name": "Field notes", "description": "How the survey was done, and a diary.",
     "datePublished": "2026-12-30", "license": ref(CC0), "author": ref(LEN, AMINA),
     "hasPart": ref("protocol.md", "diary/2026-04.md", "diary/2026-07.md", "diary/2026-10.md")},
    file("protocol.md", "Protocol", "The steps for each visit.", AMINA, "text/markdown"),
    file("diary/2026-04.md", "April diary", "Notes from the spring visit.", LEN, "text/markdown"),
    file("diary/2026-07.md", "July diary", "Notes from the summer visit.", LEN, "text/markdown"),
    file("diary/2026-10.md", "October diary", "Notes from the autumn visit.", LEN, "text/markdown"),
    SHORELINE_PLACE,
], [LEN, AMINA, STATION, CC0])

# --- One ZIP of the lot, with fixed dates so that it only changes when the content does ----------
with zipfile.ZipFile(HERE / "assets/sample.crate.zip", "w", zipfile.ZIP_DEFLATED) as z:
    for p in sorted(OUT.rglob("*")):
        if p.is_file():
            info = zipfile.ZipInfo(p.relative_to(OUT).as_posix(), (2026, 12, 30, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, p.read_bytes())
