"""Produce a local CycloneDX inventory and check reviewed license expressions."""
import json
import subprocess
import sys

approved = {
    "(MIT OR Apache-2.0) AND Unicode-3.0", "Apache-2.0", "Apache-2.0 OR MIT",
    "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
    "MIT", "MIT OR Apache-2.0", "MIT/Apache-2.0", "Unlicense OR MIT",
}
output = subprocess.check_output([
    "cargo", "metadata", "--offline", "--locked", "--format-version=1",
    "--filter-platform", "x86_64-unknown-linux-gnu",
])
metadata = json.loads(output)
components = []
for item in metadata["packages"]:
    license_expression = item["license"]
    if license_expression not in approved:
        raise SystemExit("Unreviewed dependency license expression")
    components.append({
        "type": "library",
        "name": item["name"],
        "version": item["version"],
        "licenses": [{"expression": license_expression.replace("MIT/Apache-2.0", "MIT OR Apache-2.0")}],
    })
json.dump({"bomFormat":"CycloneDX","specVersion":"1.5","version":1,
           "components":sorted(components, key=lambda item:(item["name"],item["version"]))},
          sys.stdout,indent=2)
print()
