#!/usr/bin/env python3
"""oraclebed's bridge to `crates/api/gh/validate.py`: every REST and GraphQL exchange the oracles made through the
front (`front/main.go`, one JSON line each) becomes one validate.py case.

    cases.py <ghes-3.22.json> <exchanges.jsonl> <out dir>

REST: the request's path is matched to the OpenAPI path template it serves (`/repos/{owner}/{repo}/issues/{n}`); a
GET, PATCH, POST, PUT or DELETE that names no template in GHES 3.22's description is listed as unserved by GHES and
skipped, as is a reply with no JSON body where the description has one (git's and the web's routes never get here).
GraphQL: the request's document and variables with the reply. Exchanges are deduplicated on (method, template,
status, body shape) so a long run gives one case per route and status, and `routes.tsv` lists each route with how
many exchanges it had. Prints the counts.
"""
import collections, hashlib, json, os, re, sys

spec_path, log_path, out = sys.argv[1:4]
spec = json.load(open(spec_path))
os.makedirs(out, exist_ok=True)

templates = []
for t, ops in spec["paths"].items():
    rx = "^" + re.sub(r"\\\{[^}]+\\\}", "[^/]+", re.escape(t)) + "$"
    # A literal segment beats a parameter: `/repos/{o}/{r}/issues/comments` before `/repos/{o}/{r}/issues/{n}`.
    templates.append((t.count("{"), -len(t), re.compile(rx), t, set(ops)))
templates.sort(key=lambda t: t[:2])


def template(path, method):
    for _, _, rx, t, ops in templates:
        if rx.match(path) and method.lower() in ops:
            return t
    return None


def shape(v):
    if isinstance(v, dict):
        return {k: shape(x) for k, x in sorted(v.items())}
    if isinstance(v, list):
        return [shape(v[0])] if v else []
    return type(v).__name__


seen, routes, unserved = set(), collections.Counter(), collections.Counter()
n_rest = n_gql = 0
for line in open(log_path):
    e = json.loads(line)
    path = e["path"].split("?")[0]
    key_body = hashlib.sha256(json.dumps(shape(e.get("reply")), sort_keys=True).encode()).hexdigest()[:12]
    if path == "/api/graphql":
        req = e.get("req") or {}
        if not isinstance(req, dict) or "query" not in req or not isinstance(e.get("reply"), dict):
            continue
        op = req.get("operationName") or re.sub(r"\W+", "_", req["query"].split("{")[0].strip())[:40] or "anon"
        routes[("POST", f"graphql {op}", e["status"])] += 1
        k = ("gql", req["query"], key_body)
        if k in seen:
            continue
        seen.add(k)
        n_gql += 1
        json.dump({"operation": op, "query": req["query"], "variables": req.get("variables") or {},
                   "reply": e["reply"], "agent": e.get("agent")}, open(f"{out}/gql-{n_gql:04}-{op}.json", "w"))
        continue
    api = path[len("/api/v3"):] or "/"
    t = template(api, e["method"])
    if t is None:
        unserved[(e["method"], api)] += 1
        continue
    routes[(e["method"], t, e["status"])] += 1
    k = (e["method"], t, e["status"], key_body)
    if k in seen:
        continue
    seen.add(k)
    n_rest += 1
    case = {"method": e["method"], "path": t, "status": e["status"], "body": e.get("reply")}
    if e.get("location"):
        case["location"] = e["location"]
    name = re.sub(r"\W+", "_", t).strip("_")[:60]
    json.dump(case, open(f"{out}/rest-{n_rest:04}-{e['method']}-{name}.rest.json", "w"))

with open(f"{out}/routes.tsv", "w") as f:
    for (m, t, s), n in sorted(routes.items()):
        f.write(f"{m}\t{t}\t{s}\t{n}\n")
with open(f"{out}/unserved-by-ghes.tsv", "w") as f:
    for (m, p), n in sorted(unserved.items()):
        f.write(f"{m}\t{p}\t{n}\n")
print(f"{n_rest} REST cases and {n_gql} GraphQL cases from {sum(routes.values())} exchanges over "
      f"{len({(m, t) for m, t, _ in routes})} routes; {sum(unserved.values())} exchanges on paths GHES 3.22 does not "
      f"describe")
