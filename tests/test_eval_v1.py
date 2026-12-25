"""Offline runner tests with synthetic data only."""
import io
import json
from pathlib import Path
import sys
import time
import unittest
from unittest.mock import patch
from uuid import uuid4

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import eval_v1 as runner


class EvalTests(unittest.TestCase):
    def setUp(self):
        self.path = runner.ROOT / ".cache" / ("runner-test-" + uuid4().hex)
        self.path.mkdir(parents=True)
        self.record = runner.Record(self.path, {"version": "test"})

    def test_follow_up_is_separate(self):
        self.assertEqual(len(runner.selection([])), 4)
        self.assertNotIn(runner.QWEN35, runner.selection([]))
        self.assertEqual(runner.selection(["--qwen35-only"]), [runner.QWEN35])

    def test_capture_memory_with_speed(self):
        with patch.object(runner, "ask", return_value=(b"first", dict(reasoningCharacters=0,
                          tokensPerSecond=10))), patch("eval_v1.Memory") as memory:
            memory.question_usage.return_value = dict(vramPeakGiB=12)
            runner.evaluate_one(None, self.record, "X00", "sample", memory)
            memory.start_question.assert_called_once()
            self.assertEqual(self.record.rows["X00"]["vramPeakGiB"], 12)
            self.assertEqual(self.record.rows["X00"]["tokensPerSecond"], 10)

    def test_request_is_isolated(self):
        body = runner.payload("sample")
        self.assertEqual(body["messages"], [{"role": "user", "content": "sample"}])
        self.assertNotIn("tools", body)
        self.assertFalse(body["cache_prompt"])
        self.assertFalse(body["chat_template_kwargs"]["enable_thinking"])
        self.assertEqual((body["temperature"], body["max_tokens"]), (0.3, 4096))

    def test_first_response_retained(self):
        events = [
            {"choices": [{"delta": {"content": " 繁\n"}}]},
            {"choices": [{"delta": {"content": "🌙 "}, "finish_reason": "length"}]},
            {"choices": [], "timings": {"predicted_per_second": 14.3, "predicted_n": 4096}},
        ]
        raw = "".join("data: " + json.dumps(e) + "\n\n" for e in events) + "data: [DONE]\n\n"
        result, metrics = runner.read_stream(io.BytesIO(raw.encode()), time.perf_counter()-1)
        self.assertEqual(result, " 繁\n🌙 ".encode())
        self.assertEqual(metrics["characters"], 5)
        self.assertEqual(metrics["tokensPerSecond"], 14.3)
        self.assertTrue(metrics["truncated"])
        self.assertLessEqual(metrics["ttftSeconds"], metrics["elapsedSeconds"])
        self.record.capture("X00", result, metrics)
        restored = runner.Record(self.path, {"version": "test"})
        restored.recover(["X00"])
        self.assertIn("X00", restored.rows)
        with self.assertRaises(RuntimeError):
            restored.capture("X00", b"replacement", {})
        self.assertEqual((self.path / "X00.txt").read_bytes(), result)

    def test_crash_during_publish_recovers_without_another_inference(self):
        with patch.object(self.record, "commit", side_effect=OSError):
            with self.assertRaises(OSError):
                self.record.capture("X00", b"one", {})
        recovered = runner.Record(self.path, {"version": "test"})
        recovered.recover(["X00"])
        self.assertEqual((self.path / "X00.txt").read_bytes(), b"one")
        self.assertFalse(recovered.data["interruptions"])
        with self.assertRaises(RuntimeError):
            runner.Record(self.path, {"version": "changed"})

    def test_interrupted_stream_and_blocked_request(self):
        with self.assertRaises(ConnectionError):
            runner.read_stream(io.BytesIO(b""), time.perf_counter())
        with patch.object(runner, "ask", side_effect=RuntimeError("HTTP 400")):
            with self.assertRaises(RuntimeError):
                runner.evaluate_one(None, self.record, "X00", "sample")
        with self.assertRaises(RuntimeError):
            runner.Record(self.path, {"version": "test"}).recover(["X00"])

    def test_disconnect_keeps_previous_answers_and_logs_reason(self):
        from types import SimpleNamespace
        server = SimpleNamespace(child=SimpleNamespace(poll=lambda: None))
        self.record.capture("X00", b"first", {})
        with patch.object(runner, "ask", side_effect=ConnectionResetError):
            with self.assertRaises(ConnectionResetError):
                runner.evaluate_one(server, self.record, "X01", "sample")
        resumed = runner.Record(self.path, {"version": "test"})
        resumed.recover(["X00", "X01"])
        self.assertEqual(list(resumed.rows), ["X00"])
        self.assertEqual(resumed.data["interruptions"][0]["reason"], "ConnectionResetError")
        self.assertFalse((self.path / "X01.txt").exists())

    def test_inconsistent_files_cannot_be_replaced(self):
        self.record.capture("X00", b"first", {})
        (self.path / "X00.txt").write_bytes(b"changed")
        with self.assertRaises(RuntimeError):
            self.record.recover(["X00"])
        self.assertEqual((self.path / "X00.txt").read_bytes(), b"changed")

    def test_runner_crash_logged(self):
        self.record.data["active"] = {"id": "X00"}
        self.record.save()
        restored = runner.Record(self.path, {"version": "test"})
        restored.recover(["X00"])
        self.assertEqual(restored.data["interruptions"][0]["id"], "X00")
        self.assertFalse(restored.rows)


if __name__ == "__main__":
    unittest.main()
