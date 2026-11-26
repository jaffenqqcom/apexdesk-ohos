import json, re, pathlib
p = pathlib.Path("/storage/Users/currentUser/workspace/apexdesk-ohos/packaging/ohos/hap/build-profile.json5")
s = p.read_text()
d = json.loads(s)
d["app"].pop("signingConfigs", None)
for prod in d["app"]["products"]:
    prod.pop("signingConfig", None)
p.write_text(json.dumps(d, indent=2, ensure_ascii=False) + "\n")
print("ok")
