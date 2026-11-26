import json, pathlib, time, uuid
L = pathlib.Path("/storage/Users/currentUser/workspace/command-line-tools/sdk/default/openharmony/toolchains/lib")
out = pathlib.Path("/storage/Users/currentUser/workspace/apexdesk-ohos/packaging/ohos/hap/signing")
out.mkdir(parents=True, exist_ok=True)
t = json.loads((L / "UnsgnedDebugProfileTemplate.json").read_text())
now = int(time.time())
t["uuid"] = str(uuid.uuid4())
t["validity"] = {"not-before": now - 86400, "not-after": now + 86400 * 3650}
t["bundle-info"]["bundle-name"] = "com.apexdesk.office"
t["bundle-info"]["apl"] = "normal"
t["bundle-info"]["app-feature"] = "hos_normal_app"
t["debug-info"]["device-ids"] = ["6464FA26191B6C823F1075E1CCB446CFD920B46623D07D335F1741FB5825B580"]
t["debug-info"]["device-id-type"] = "udid"
(out / "apexdesk-profile.json").write_text(json.dumps(t, indent=2))
print((out / "apexdesk-profile.json"))
