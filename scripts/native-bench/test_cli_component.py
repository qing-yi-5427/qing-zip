"""Offline package mapping tests. No child process or file access."""
from copy import deepcopy
import unittest

import cli_component
from cli_variant_stage import validate_layout
from test_cli_cross import synthetic


def planned():
    data = synthetic()
    item = data["candidates"][1]
    item.update(name="component", library=dict(sha256="pinned"), build=dict(image=dict(pin="pinned")))
    data["names"][1] = item["name"]
    for leg in data["legs"]:
        leg["builds"]["candidate"]["package"][cli_component.DLL] = "pinned"
    return data


class Components(unittest.TestCase):
    def test_component_belongs_only_to_the_candidate(self):
        original = planned()
        validate_layout(original)
        for direction in (0, 1):
            for role in ("baseline", "candidate"):
                data = deepcopy(original)
                data["legs"][direction]["builds"][role]["package"][cli_component.DLL] = "other"
                with self.assertRaises(RuntimeError):
                    validate_layout(data)

    def test_missing_or_wrong_library_fails(self):
        data = planned()
        del data["legs"][1]["builds"]["candidate"]["package"][cli_component.DLL]
        with self.assertRaises(RuntimeError):
            validate_layout(data)
        data = planned()
        data["candidates"][1]["build"]["image"]["pin"] = "other"
        with self.assertRaises(RuntimeError):
            validate_layout(data)

    def test_release_cannot_claim_a_library(self):
        data = planned()
        data["candidates"][0]["library"] = {"sha256": "other"}
        with self.assertRaises(RuntimeError):
            validate_layout(data)


if __name__ == "__main__":
    unittest.main()
