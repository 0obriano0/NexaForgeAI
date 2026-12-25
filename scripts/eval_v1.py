"""Run selected no-system, thinking-off local evaluations. No grading or execution.

Windows x64, Python 3.11+. Run with python -B scripts/eval_v1.py.
Ctrl+C finishes the current question before stopping. Reuse the command to resume.
"""
import argparse
import hashlib
import http.client
import json
import os
import re
import signal
import time
from datetime import datetime, timezone
from contextlib import contextmanager

from eval_host import BUILD, DATA, HOST, MODELS, ROOT, Memory, Server, digest, require, verify_engine

QUESTIONS = ROOT / "claude/evals/v1/questions.json"
DEST = DATA / "eval-v1"
# Fixed placement for comparability on the 16 GiB test GPU.
QWEN35 = "nexaforge-b464ac01e462c27440722fadf98c6f379797f2029b8599d642ab54515a88acbd"
PLANS = {
    "qwen3-8b-q4_k_m": ("Qwen3-8B", 0, 7.5, 11),
    "qwen3-30b-a3b-instruct-2507-q4_k_m": ("Qwen3-30B-A3B-Instruct-2507", 39, 7.65, 23),
    "gemma-4-12b-it-qat-q4_0": ("Gemma-4-12B-it-qat", 0, 7.5, 14),
    "qwen4-35b-a3b-q4_k_m": ("Qwen4-35B-A3B", 38, 7.5, 27),
    QWEN35: ("Qwen3.5-9B", 0, 7.5, 11),
}
SETTINGS = dict(context=8192, max_tokens=4096, temperature=0.3, thinking=False,
                system=None, tools=False, parallel=1, cache_prompt=False, seed="engine default")
stopping = False


def request_stop(*_):
    global stopping
    stopping = True
    print("Stopping at the next question boundary.", flush=True)


def now():
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds")


def payload(prompt, warmup=False):
    return dict(model="local-eval", messages=[dict(role="user", content=prompt)],
                temperature=SETTINGS["temperature"], max_tokens=16 if warmup else SETTINGS["max_tokens"],
                chat_template_kwargs={"enable_thinking": False}, cache_prompt=False,
                stream=True, stream_options={"include_usage": True})


def read_stream(stream, start):
    first = finish = count = rate = None
    text = []
    reasoning = 0
    done = False
    for line in stream:
        if not line.startswith(b"data:"):
            continue
        data = line[5:].strip()
        if data == b"[DONE]":
            done = True
            break
        event = json.loads(data)
        require("error" not in event, "Engine error event: do not retry automatically")
        choice = (event.get("choices") or [{}])[0]
        delta = choice.get("delta") or {}
        part = delta.get("content")
        if part:
            if first is None:
                first = time.perf_counter() - start
            text.append(part)
        reasoning += len(delta.get("reasoning_content") or delta.get("reasoning") or "")
        finish = choice.get("finish_reason") or finish
        timing = event.get("timings") or {}
        rate = timing.get("predicted_per_second", rate)
        count = (event.get("usage") or {}).get("completion_tokens", timing.get("predicted_n", count))
    elapsed = time.perf_counter() - start
    if not done and not finish:
        raise ConnectionError("Interrupted SSE stream")
    require(finish is not None, "Missing finish reason")
    answer = "".join(text)
    stats = dict(ttftSeconds=first, elapsedSeconds=elapsed, characters=len(answer),
                 charactersPerSecond=len(answer)/elapsed, tokens=count, tokensPerSecond=rate,
                 finish=finish, truncated=finish == "length", reasoningCharacters=reasoning,
                 receivedDone=done)
    return answer.encode("utf-8"), stats


def ask(server, prompt, warmup=False):
    body = json.dumps(payload(prompt, warmup), ensure_ascii=False).encode("utf-8")
    connection = http.client.HTTPConnection(HOST, server.port, timeout=900)
    try:
        start = time.perf_counter()
        connection.request("POST", "/v1/chat/completions", body, server.headers())
        response = connection.getresponse()
        require(response.status == 200, f"HTTP {response.status} (not retryable)")
        return read_stream(response, start)
    finally:
        connection.close()


def publish_json(path, data):
    tmp = path.with_name(".run-" + os.urandom(8).hex() + ".tmp")
    with tmp.open("xb") as f:
        f.write((json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode())
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Record:
    """A first response and its metrics are journaled together before publishing the text."""
    def __init__(self, folder, identity):
        self.folder = folder
        self.path = folder / "run.json"
        require(self.path.resolve() == self.path, "Redirected run file")
        if self.path.exists():
            self.data = json.loads(self.path.read_text("utf-8"))
            require(self.data["identity"] == identity, "Run inputs changed")
        else:
            self.data = dict(identity=identity, sessions=[], results={}, interruptions=[],
                             startedUtc=now(), peakGiB={"ramGiB": 0, "vramGiB": 0})
        self.rows = self.data["results"]

    def save(self):
        publish_json(self.path, self.data)

    def recover(self, ids):
        pending = self.data.get("pending")
        if pending:
            require(pending["id"] in ids, "Invalid journal ID")
            self.commit()
        for item, row in self.rows.items():
            require(item in ids, "Unknown ID")
            path = self.folder / (item + ".txt")
            require(path.resolve() == path and digest(path) == row["sha256"], "Saved answer changed")
        require({p.name for p in self.folder.glob("*.txt")} == {k+".txt" for k in self.rows},
                "Untracked answer present. Never overwrite or re-ask.")
        require(not self.data.get("blocked"), "Run blocked on a non-connection error")
        active = self.data.pop("active", None)
        if active:
            require(active["id"] in ids and active["id"] not in self.rows, "Invalid active ID")
            self.data["interruptions"].append(dict(**active, observedUtc=now(),
                reason="Runner terminated before journaling a completed response"))
            self.save()

    def commit(self):
        entry = self.data["pending"]
        item, row = entry["id"], entry["metrics"]
        raw = entry["text"].encode("utf-8")
        require(sha(raw) == row["sha256"], "Journal mismatch")
        path = self.folder / (item + ".txt")
        require(path.resolve() == path, "Redirected answer")
        if not path.exists():
            tmp = self.folder / (item + "." + os.urandom(8).hex() + ".tmp")
            with tmp.open("xb") as f:
                f.write(raw)
                f.flush()
                os.fsync(f.fileno())
            # On Windows rename fails if a destination already exists.
            tmp.rename(path)
        require(digest(path) == row["sha256"], "Existing first answer differs")
        self.rows[item] = row
        self.data.pop("pending")
        self.data.pop("active", None)
        self.save()

    def capture(self, item, answer, stats):
        require(item not in self.rows and "pending" not in self.data, "First answer already exists")
        stats.update(sha256=sha(answer), finishedUtc=now(), session=len(self.data["sessions"]))
        self.data["pending"] = dict(id=item, text=answer.decode("utf-8"), metrics=stats)
        self.save()
        self.commit()


def load_questions():
    # The only exam input. Never open supporting documents or a grading program.
    require(QUESTIONS.resolve() == QUESTIONS, "Redirected question set")
    raw = QUESTIONS.read_bytes()
    source = json.loads(raw)
    require(str(source["version"]) == "1.0", "Expected v1.0")
    questions = [(q["id"], q["prompt"]) for q in source["questions"]]
    require(len(questions) == len(set(i for i, _ in questions)) == 30, "Unexpected question count")
    for item, text in questions:
        require(re.fullmatch("[A-Z][0-9]{2}", item) and isinstance(text, str) and text, "Invalid input")
    return questions, sha(raw)


def evaluate_one(server, record, item, prompt, memory=None):
    record.data["active"] = dict(id=item, startedUtc=now())
    record.save()
    try:
        if memory:
            memory.start_question()
        raw, stats = ask(server, prompt)
        if memory:
            stats.update(memory.question_usage())
    except (ConnectionError, http.client.IncompleteRead, TimeoutError) as error:
        attempt = record.data.pop("active")
        record.data["interruptions"].append(dict(**attempt, observedUtc=now(),
            reason=type(error).__name__, engineExitCode=server.child.poll()))
        record.save()
        raise
    except Exception as error:
        record.data["blocked"] = type(error).__name__
        record.save()
        raise
    record.capture(item, raw, stats)
    require(not stats["reasoningCharacters"], "Unexpected reasoning. Original answer retained.")


def run_model(key, questions, question_hash, exe_hash):
    name, cpu, min_vram, min_ram = PLANS[key]
    folder = DEST / name
    require(folder.resolve() == folder, "Redirected output folder")
    folder.mkdir(exist_ok=True)
    manifest = json.loads((MODELS / "models.json").read_text("utf-8-sig"))
    model, = [m for m in manifest["models"] if m["id"] == key]
    files = [f for f in model["files"] if f["role"] == "model"]
    require(len(files) == (3 if key.startswith("qwen4") else 1), "Wrong part count")
    # Use a fixed 32/48 layer split on Gemma to leave headroom on a shared GPU.
    layers = "32" if key.startswith("gemma") else "all"
    ident = dict(model=name, modelId=key, quantization=model["quantization"], files=files,
                 engine="llama.cpp " + BUILD, serverSHA256=exe_hash,
                 questionSet="v1.0", questionsSHA256=question_hash, settings=SETTINGS,
                 placement=dict(device="CUDA0", gpuLayers=layers, cpuMoe=cpu, fit="off", lazyMode="auto"))
    record = Record(folder, ident)
    record.recover([item for item, _ in questions])
    state = record.data
    if state.get("complete"):
        require(len(record.rows) == len(questions), "Incomplete run marked complete")
        return
    if len(record.rows) == len(questions):
        state.update(complete=True, finishedUtc=now())
        record.save()
        return
    require(not any(row["reasoningCharacters"] for row in record.rows.values()), "Unexpected reasoning")
    print(name, "checking files", flush=True)
    begin = time.perf_counter()
    for f in files:
        require(re.fullmatch(r"llm/(?:[A-Za-z0-9_-][A-Za-z0-9_.-]*/){1,2}[A-Za-z0-9_.-]+\.gguf", f["path"]), "Invalid model name")
        path = MODELS / f["path"]
        require(path.resolve() == path and path.is_relative_to(MODELS) and path.suffix == ".gguf",
                "Invalid model path")
        require(path.stat().st_size == f["sizeBytes"] and digest(path) == f["sha256"],
                "Wrong model file: " + path.name)
    if stopping:
        return
    session = dict(startedUtc=now(), verifySeconds=time.perf_counter()-begin,
                   samplePeriodSeconds=0.1, memoryScope="system-wide, including load/warm-up")
    state["sessions"].append(session)
    with Memory() as memory:
        session["gpu"] = memory.name
        until = time.monotonic() + 900
        while True:
            free = memory.sample()
            if free["ramFreeGiB"] >= min_ram and free["vramFreeGiB"] >= min_vram:
                break
            if stopping:
                return
            require(time.monotonic() < until, "Insufficient free memory. Resume later.")
            time.sleep(3)
        session["before"] = free
        record.save()
        start = time.perf_counter()
        try:
            with Server(MODELS / files[0]["path"], cpu, layers) as server:
                session.update(loadSeconds=time.perf_counter()-start, gpuLayersVerified=server.layers,
                               cpuExpertLayersVerified=len(server.observed))
                reply, warmup = ask(server, "Reply with a single dot.", warmup=True)
                require(reply.strip() and not warmup["reasoningCharacters"], "Warm-up failed")
                print(name, "GPU placement and warm-up reply verified", flush=True)
                session.update(warmupSeconds=warmup["elapsedSeconds"], timedStartUtc=now())
                record.save()
                timer = time.perf_counter()
                try:
                    for item, prompt in questions:
                        if stopping:
                            break
                        if item in record.rows:
                            continue
                        require(not memory.error, "Memory sampling failed")
                        evaluate_one(server, record, item, prompt, memory)
                        session["timedSeconds"] = time.perf_counter()-timer
                        update_peak(state, session, memory)
                        record.save()
                        print(name, len(record.rows), "of", len(questions), flush=True)
                finally:
                    session.update(timedSeconds=time.perf_counter()-timer, timedEndUtc=now())
        finally:
            time.sleep(1)
            session.update(after=memory.sample(), endedUtc=now(), memoryError=memory.error)
            update_peak(state, session, memory)
            record.save()
    complete = len(record.rows) == len(questions)
    state.update(complete=complete, finishedUtc=now() if complete else None)
    record.save()


def update_peak(state, session, memory):
    session["peakGiB"] = memory.peak.copy()
    for k, v in memory.peak.items():
        state["peakGiB"][k] = max(state["peakGiB"][k], v)


@contextmanager
def exclusive():
    import msvcrt
    require(DEST.resolve() == DEST, "Redirected evaluation directory")
    DEST.mkdir(exist_ok=True)
    lock_path = DEST / ".runner.lock"
    require(lock_path.resolve() == lock_path, "Redirected lock file")
    with lock_path.open("a+b") as lock:
        lock.seek(0)
        msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        yield


def selection(args=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--qwen35-only", action="store_true", help="Only the Qwen3.5-9B follow-up")
    if parser.parse_args(args).qwen35_only:
        return [QWEN35]
    return [k for k in PLANS if k != QWEN35]


def main():
    require(os.name == "nt", "Windows only")
    signal.signal(signal.SIGINT, request_stop)
    keys = selection()
    questions, question_hash = load_questions()
    with exclusive():
        exe_hash = verify_engine()
        for key in keys:
            if stopping:
                break
            run_model(key, questions, question_hash, exe_hash)


if __name__ == "__main__":
    main()
