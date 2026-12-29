import ast
import json
import subprocess
import sys
import urllib.request
from pathlib import Path

SOURCE = "https://raw.githubusercontent.com/yt-dlp/yt-dlp/master/yt_dlp/extractor/youtube/"
CLIENTS = SOURCE + "_base.py"
SOLVER = SOURCE + "jsc/_builtin/vendor/_info.py"
LABEL = "upstream"
TITLE = "yt-dlp changed how it asks YouTube"
SAME_CLIENT = {"visionos": "visionos", "web_remix": "web_music"}
VERSION_COMES_FROM_YOUTUBES_PAGE = {"web_remix"}


def download(address):
    with urllib.request.urlopen(address, timeout=30) as answer:
        return answer.read().decode()


def assigned(source, name):
    for statement in ast.parse(source).body:
        if isinstance(statement, ast.Assign) and statement.targets[0].id == name:
            return statement.value
    raise LookupError(f"yt-dlp has no {name} any more")


def entries(node):
    if not isinstance(node, ast.Dict):
        return {}
    keys = [key.value if isinstance(key, ast.Constant) else None for key in node.keys]
    return {key: value for key, value in zip(keys, node.values) if key}


def constants(node):
    found = entries(node).items()
    return {key: value.value for key, value in found if isinstance(value, ast.Constant)}


def differences(rules, clients_source, solver_source):
    clients = entries(assigned(clients_source, "INNERTUBE_CLIENTS"))
    for name, ours in rules["clients"].items():
        if SAME_CLIENT[name] not in clients:
            yield f"`{name}` is gone"
            continue
        theirs = entries(clients[SAME_CLIENT[name]])
        context = constants(entries(theirs["INNERTUBE_CONTEXT"])["client"])
        number = constants(clients[SAME_CLIENT[name]]).get("INNERTUBE_CONTEXT_CLIENT_NAME")
        pairs = {"clientName": (ours["name"], context.pop("clientName", None))}
        pairs["id"] = (ours["id"], number)
        version = context.pop("clientVersion", None)
        if name not in VERSION_COMES_FROM_YOUTUBES_PAGE:
            pairs["clientVersion"] = (ours["version"], version)
        pairs["userAgent"] = (ours.get("user_agent"), context.pop("userAgent", None))
        own_context = ours.get("context", {})
        for key in sorted(own_context.keys() | context.keys()):
            pairs[key] = (own_context.get(key), context.get(key))
        for key, (own, other) in pairs.items():
            if own != other:
                yield f"`{name}`, `{key}`: we send `{own}`, yt-dlp sends `{other}`"
        if not ours["needs_solver"] and "GVS_PO_TOKEN_POLICY" in theirs:
            yield f"`{name}` may need a PO token for its streams now"
    solver = ast.literal_eval(assigned(solver_source, "VERSION"))
    if solver != rules["solver"]["version"]:
        yield f"EJS: we have {rules['solver']['version']}, yt-dlp has {solver}"


def gh(*arguments):
    done = subprocess.run(["gh", *arguments], check=True, capture_output=True, text=True)
    return done.stdout


def report(found):
    lines = "\n".join(f"- {line}" for line in found)
    body = f"Compared with `rules/rules.json`:\n\n{lines}\n\nThe list: {CLIENTS}"
    known = json.loads(
        gh("issue", "list", "--label", LABEL, "--state", "all", "--json", "number,body,state")
    )
    if any(issue["body"].replace("\r", "").strip() == body for issue in known):
        return
    still_open = [str(issue["number"]) for issue in known if issue["state"] == "OPEN"]
    if still_open:
        gh("issue", "edit", still_open[0], "--body", body)
    else:
        gh("label", "create", LABEL, "--force", "--description", "Found by the daily comparison")
        gh("issue", "create", "--title", TITLE, "--label", LABEL, "--body", body)


def main():
    rules = json.loads(Path("rules/rules.json").read_text(encoding="utf-8"))
    found = list(differences(rules, download(CLIENTS), download(SOLVER)))
    print("\n".join(found) or "nothing changed")
    if found and "--report" in sys.argv:
        report(found)


if __name__ == "__main__":
    main()
