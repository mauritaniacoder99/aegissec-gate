"""Run the immutable gold corpus through SDK 1.23.3 and a test-only local host."""
import asyncio
import importlib.metadata
import json
import pathlib
import sys
import tempfile
from collections import Counter
from datetime import timedelta

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


if not __debug__:
    raise SystemExit("This checker requires Python assertions enabled")


async def main():
    assert importlib.metadata.version("mcp") == "1.23.3"
    root = pathlib.Path(__file__).resolve().parents[1]
    corpus = json.loads((root / "fixtures" / "corpus.json").read_text())
    binary = str(pathlib.Path(sys.argv[1]).resolve(strict=True))
    observed = Counter()
    arrivals = 0
    for case in corpus:
        with tempfile.TemporaryDirectory(prefix="sdk corpus ") as tmp:
            tmp = pathlib.Path(tmp)

            def operator_step(data):
                staged = tmp / "stage.json"
                staged.write_text(json.dumps(data))
                staged.replace(tmp / "operator-step.json")

            operator_step({"now": 0})
            references = {}
            params = StdioServerParameters(command=binary, args=[str(tmp)])
            async with stdio_client(params) as (reader, writer):
                async with ClientSession(reader, writer, read_timeout_seconds=timedelta(seconds=5)) as client:
                    assert (await client.initialize()).protocolVersion == "2025-11-25"
                    for index, (actor, action, reference, expected) in enumerate(case["steps"]):
                        if actor == "op":
                            operator_step({"now": index, "control": action, "scope": reference,
                                           "review": references.get(reference)})
                            await client.send_ping()
                            actual = "OK"
                        else:
                            operator_step({"now": index, "binding": actor})
                            result = await client.call_tool(action, {"operation_id": reference})
                            receipt = result.structuredContent
                            actual = "DUPLICATE" if receipt["duplicate"] else receipt["verdict"]
                            if actual == "HOLD":
                                references[reference] = receipt["reference"]
                        assert expected == actual, (case["case"], index, expected, actual)
                        observed[actual] += 1
                    status = json.loads((tmp / "status.json").read_text())
                    assert {zone: val["spent"] for zone, val in status["zones"].items()} == case["spent"]
                    assert status["unknown"] == 0
            records = [json.loads(line) for line in (tmp / "receiver.jsonl").read_text().splitlines()]
            assert [record["operation"] for record in records] == case["received"]
            arrivals += len(records)
    print(json.dumps({"schema":1, "profile":"fixture_host_sdk_stdio", "sdk":"1.23.3",
                      "protocol":"2025-11-25", "passed_traces":len(corpus),
                      "observed":dict(observed), "receiver_arrivals":arrivals}))


asyncio.run(main())
