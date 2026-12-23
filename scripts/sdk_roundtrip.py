"""Optional native SDK test using an already installed mcp==1.23.3."""
import asyncio
from contextlib import chdir
import importlib.metadata
import json
import pathlib
import subprocess
import sys
import tempfile

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


async def main():
    if not __debug__:
        raise SystemExit("Qualification requires Python assertions enabled")
    assert importlib.metadata.version("mcp") == "1.23.3"
    binary = str(pathlib.Path(sys.argv[1]).resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="sdk drill ") as temp:
        root = pathlib.Path(temp) / "\u062d\u0627\u0644\u0629 gate"

        def admin(command, *args):
            return subprocess.check_output([binary, command, root.name, *map(str, args)],
                                           text=True, cwd=temp, timeout=5)

        admin("init")
        socket_probe = __import__("socket")
        try:
            with chdir(temp), socket_probe.socket(socket_probe.AF_UNIX) as endpoint:
                endpoint.bind("probe.sock")
            commands = True
        except PermissionError:
            commands = False
        params = StdioServerParameters(
            command=binary, cwd=temp, args=["serve", "--stdio" if commands else "--stdio-demo", root.name]
        )
        if pathlib.Path(params.cwd or ".").resolve() != pathlib.Path(temp).resolve():
            raise RuntimeError("SDK did not retain the requested working directory")
        submissions = 0
        async with stdio_client(params) as (reader, writer):
            async with ClientSession(reader, writer) as session:
                ready = await session.initialize()
                assert ready.protocolVersion == "2025-11-25"
                assert {item.name for item in (await session.list_tools()).tools} == {
                    "read", "restricted", "note", "publish"
                }

                async def call(action, operation, expected):
                    nonlocal submissions
                    result = await session.call_tool(action, {"operation_id": operation})
                    submissions += 1
                    assert result.structuredContent["verdict"] == expected, result
                    return result.structuredContent

                hold = await call("publish", "p1", "HOLD")
                if commands:
                    admin("review", hold["reference"])
                    admin("freeze", "A")
                    await call("read", "r1", "DENY")
                    admin("release", "A")
                    hold = await call("publish", "p1", "HOLD")
                    admin("review", hold["reference"])
                    await call("publish", "p1", "ADMIT")
                    assert (await call("publish", "p1", "ADMIT"))["duplicate"]
                await call("restricted", "r2", "ADMIT")
                await call("publish", "p2", "DENY")
                await call("note", "n1", "ADMIT")
                assert (await call("note", "n1", "ADMIT"))["duplicate"]
                if commands:
                    status = json.loads(admin("status", "--json"))
                    assert status["zones"]["A"]["spent"] == 2
                    assert status["confirmed_effects"] == 0
                elif not commands:
                    assert (await call("note", "n2", "ADMIT"))["phase"] == "RECEIVED"
                if commands:
                    admin("freeze", "A")
        if not commands:
            status = json.loads(admin("status", "--json"))
            assert status["zones"]["A"]["spent"] == 2
            admin("freeze", "A")
        async with stdio_client(params) as (reader, writer):
            async with ClientSession(reader, writer) as session:
                await session.initialize()
                result = await session.call_tool("read", {"operation_id": "r3"})
                submissions += 1
                assert result.structuredContent["reason"] == "FREEZE_ACTIVE"
        records = [json.loads(line) for line in (root / "receiver.jsonl").read_text().splitlines()]
        assert [record["operation"] for record in records] == (["p1", "r2", "n1"] if commands else ["r2", "n1", "n2"])
        print(json.dumps({"sdk":"1.23.3","protocol":"2025-11-25","process_sessions":2,
                          "tool_submissions":submissions,"receiver_arrivals":3,"live_operator_socket":commands,"result":"passed"}))


asyncio.run(main())
