from __future__ import annotations

import json
from pathlib import Path

import pytest

from bathyal import AsyncBathyal, Bathyal

SPEC_PATH = Path(__file__).resolve().parents[2] / "openapi" / "bathyal.json"


def _operation_ids() -> list[str]:
    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))
    ops: list[str] = []
    for methods in spec["paths"].values():
        for http_method, operation in methods.items():
            if http_method.lower() in {"get", "post", "put", "patch", "delete"}:
                op_id = operation.get("operationId")
                if op_id:
                    ops.append(op_id)
    return ops


def test_spec_has_operations() -> None:
    ops = _operation_ids()
    assert len(ops) >= 13
    assert "extract" in ops


@pytest.mark.parametrize("operation_id", _operation_ids())
def test_operation_parity(operation_id: str) -> None:
    assert callable(getattr(Bathyal, operation_id, None))
    assert callable(getattr(AsyncBathyal, operation_id, None))


def test_companion_and_iterator_methods_present() -> None:
    for name in (
        "get_version_markdown",
        "search_iter",
        "list_hits_iter",
        "list_monitor_hits_iter",
    ):
        assert callable(getattr(Bathyal, name, None))
        assert callable(getattr(AsyncBathyal, name, None))
