"""Tests for fixture_scrub.py; the mirror job runs them before it filters (python3 -m unittest)."""
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fixture_scrub import Leak, leaks_in, scrub  # noqa: E402

TEXT = (
    "## Approved command prefixes\r\nThe following prefix rules have already been approved: "
    '- ["git", "commit", "-m", "other work"]\n- ["rg", "--files"]\n'
    "[Some commands were truncated]\n The writable root is here.\n"
)


def line(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


class Codex(unittest.TestCase):
    def test_the_approved_commands_go_and_the_rest_keeps_its_bytes(self):
        row = line({"z": 1, "permissions": {"approved_command_prefixes": [["git", "push"]], "b": "x"},
                    "content": [{"text": TEXT}]})
        data = (row + "\n" + line({"other": [["git", "status"]]}) + "\n").encode()
        out = scrub("fixtures/codex-0.169.0/rollout/c01/r.jsonl", data).decode()
        first, second, _ = out.split("\n")
        o = json.loads(first)
        self.assertEqual(o["permissions"]["approved_command_prefixes"], [])
        self.assertEqual(
            o["content"][0]["text"],
            "## Approved command prefixes\r\nThe following prefix rules have already been approved: "
            "- (not recorded)\n The writable root is here.\n",
        )
        self.assertTrue(first.startswith('{"z":1,"permissions":{"approved_command_prefixes":[],"b":"x"}'))
        self.assertEqual(second, line({"other": [["git", "status"]]}))

    def test_the_same_text_twice_in_a_line_is_scrubbed_in_both(self):
        # 7b.46 review finding 6: a line carrying the permissions text in two fields was refused.
        row = line({"turn": {"text": TEXT}, "content": [{"text": TEXT}]})
        out = scrub("fixtures/codex-0.169.0/rollout/c01/r.jsonl", (row + "\n").encode()).decode()
        o = json.loads(out.split("\n")[0])
        self.assertNotIn('- ["git"', o["turn"]["text"])
        self.assertEqual(o["turn"]["text"], o["content"][0]["text"])

    def test_a_clean_file_comes_back_as_the_same_object(self):
        data = (line({"approved_command_prefixes": []}) + "\n").encode()
        self.assertIs(scrub("fixtures/codex-0.169.0/x.jsonl", data), data)


class Agy(unittest.TestCase):
    def test_only_the_sandboxs_sessions_stay(self):
        sessions = [
            {"sessionId": "a", "cwd": "/E:/Development/Hive-agy-sandbox", "title": "Echo"},
            {"sessionId": "b", "cwd": "/E:/Development/Other", "title": "Private"},
            {"sessionId": "c", "cwd": "E:" + chr(92) + "Development" + chr(92) + "Hive-agy-sandbox"},
        ]
        data = (line({"msg": {"result": {"sessions": sessions}}}) + "\n").encode()
        out = json.loads(scrub("fixtures/agy-1.5.24/stream/a11.jsonl", data).decode().split("\n")[0])
        self.assertEqual([s["sessionId"] for s in out["msg"]["result"]["sessions"]], ["a", "c"])


class Check(unittest.TestCase):
    def test_what_survives_a_scrub_is_refused(self):
        # A Claude fixture gets no scrub, so its approved list or session is refused, not cut.
        for obj, what in [
            ({"approved_command_prefixes": [["x"]]}, "approved commands"),
            ({"t": TEXT}, "the approved-commands text"),
            ({"sessions": [{"cwd": "/E:/Other"}]}, "a session outside the sandbox"),
            ({"e": "someone@gmail.com"}, "email someone@gmail.com"),
        ]:
            with self.assertRaises(Leak, msg=what) as caught:
                scrub("fixtures/cli-2.1.332/stream/p00.jsonl", line(obj).encode())
            self.assertIn(what, str(caught.exception))

    def test_the_placeholders_pass(self):
        self.assertEqual(leaks_in(line({"e": "user@example.com", "n": "noreply@anthropic.com"})), [])


if __name__ == "__main__":
    unittest.main()
