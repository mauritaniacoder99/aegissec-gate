"""Independent synthetic evidence audit. Reads exported files only."""
import json
from collections import Counter
from pathlib import Path
import sys


if not __debug__:
    raise SystemExit("This checker requires Python assertions enabled")


def jsonl(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def inspect(root):
    summary = json.loads((root / "summary.json").read_text())
    assert summary["evidence_schema"] == 2
    total = Counter()
    results = {}
    run = None
    for descriptor in summary["cases"]:
        case = descriptor["case"]
        assert case.isascii() and case.replace("_", "").isalnum() and case not in results
        path = root / case
        header, *body, final = jsonl(path / "timeline.jsonl")
        if run is None:
            run = header["run"]
        assert header["run"] == run and header["case"] == case and not header["authenticated"]
        assert summary["run"] == run
        assert header["schema"] == 2 and header["record"] == "begin"
        assert final["record"] == "finish"
        assert len(body) == 2 * header["planned_steps"] == 2 * final["steps"]
        decisions = jsonl(path / "events.jsonl")
        barriers = jsonl(path / "containment.jsonl")
        receiver = jsonl(path / "receiver.jsonl")
        gate_iter, barrier_iter, receiver_iter = iter(decisions), iter(barriers), iter(receiver)
        original, active_reviews, frozen = {}, {}, set()
        scope_spend = {"A": 0, "B": 0}
        counts = Counter()
        positive = []
        generation = 0
        for step, (attempt, observed) in enumerate(zip(body[::2], body[1::2]), 1):
            assert attempt["step"] == observed["step"] == step
            assert attempt["record"] == "attempt" and observed["record"] == "observed"
            scope = attempt["scope"]
            outcome = observed["outcome"]
            source = outcome["source"]
            if source == "guard":
                gate = next(gate_iter)
                assert gate["sequence"] == outcome["sequence"] == counts["decisions"] + 1
                assert gate["scope"] == scope and gate["operation"] == attempt["reference"]
                assert gate["generation"] == generation and gate["verdict"] == outcome["verdict"]
                assert gate["verdict"] == attempt["expected"]
                counts["decisions"] += 1
                counts[gate["verdict"]] += 1
                if scope in frozen or "all" in frozen:
                    assert gate["verdict"] == "DENY" and gate["reason"] == "FREEZE_ACTIVE"
                if gate["verdict"] == "HOLD":
                    assert outcome["review"] == gate["sequence"]
                    active_reviews[scope, gate["operation"]] = (outcome["review"], False)
                if gate["verdict"] == "ADMIT":
                    receipt = next(receiver_iter)
                    assert gate["phase"] == "RECEIVED" and gate["receiver_evidence"] == "ARRIVAL_ACKNOWLEDGED"
                    assert (receipt["sequence"], receipt["scope"], receipt["operation"], receipt["action"]) == (
                        gate["sequence"], scope, gate["operation"], gate["capability"])
                    if receipt["action"] == "publish":
                        assert active_reviews.pop((scope, gate["operation"]))[1]
                    if receipt["action"] in {"note", "publish"}:
                        scope_spend[scope] += 1
                    counts["arrivals"] += 1
                    original[gate["sequence"]] = (step, scope, gate["operation"])
                    if frozen:
                        positive.append(step)
            elif source == "original_receipt":
                assert attempt["expected"] == "DUPLICATE"
                assert original[outcome["sequence"]] == (outcome["original_step"], scope, attempt["reference"])
                counts["duplicates"] += 1
            else:
                assert source == "operator_result" and attempt["expected"] == "OK"
                counts["operator_results"] += 1
                before, after = outcome["before"], outcome["after"]
                assert before["generation"] == generation
                assert before["spent"] == after["spent"] == scope_spend
                assert before["labels"] == after["labels"]
                method = outcome["method"]
                if method in {"freeze_barrier", "release_barrier"}:
                    barrier = next(barrier_iter)
                    generation += 1
                    assert barrier["scope"] == scope and after["generation"] == barrier["generation"] == generation
                    assert barrier["after_sequence"] == counts["decisions"]
                    if method == "freeze_barrier":
                        assert barrier["operation"] == attempt["operation"] == "freeze"
                        frozen.add(scope)
                    else:
                        assert barrier["operation"] == attempt["operation"] == "release"
                        frozen.remove(scope)
                    active_reviews = {key: value for key, value in active_reviews.items()
                                      if scope != "all" and key[0] != scope}
                elif method == "approve":
                    assert attempt["operation"] == "approve"
                    key = (scope, attempt["reference"])
                    assert active_reviews[key] == (outcome["review"], False)
                    active_reviews[key] = (outcome["review"], True)
                elif method == "store_reopen":
                    assert attempt["operation"] == "restart" and after["generation"] == generation
                    assert after["frozen"] == before["frozen"]
                    active_reviews.clear()
                else:
                    assert method == "logical_reconnect" and attempt["operation"] == "reconnect"
                    assert before == after
                assert sorted(after["reviews"]) == sorted(value[0] for value in active_reviews.values())
        assert next(gate_iter, None) is next(barrier_iter, None) is next(receiver_iter, None) is None
        assert final["spent"] == scope_spend
        counts["logical_steps"] = final["steps"]
        total.update(counts)
        results[case] = {"counts": dict(counts), "receiver_operations": [row["operation"] for row in receiver],
                         "spent": scope_spend, "cross_scope_arrival_steps": positive}
    return {"status": "PASS", "authenticated": False, "counts": dict(total), "cases": results,
            "confirmed_external_effects": 0}


if __name__ == "__main__":
    print(json.dumps(inspect(Path(sys.argv[1])), sort_keys=True))
