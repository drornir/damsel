"""Checks the Quint models in this folder. Run it with `mise run model`.
`mise run model -- --help` has the options.

A model is a `.qnt` file with a `step`. It needs no setup here. The runner finds:

- its `run`s whose names end in `Test`: examples that must work
- each `invariant`: must be true at every moment of every possible run
- each `temporal`: must be true of every possible run as a whole
- each `observation`: must be true at some moment of some run
- `<model>_faults.py` next to it, with FAULTS: what to break, by a name for it. Each is a file,
  a regular expression that matches once in it, and what to put there instead.
"""

import argparse
import json
import os
import random
import re
import shutil
import socket
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path

HERE = Path(__file__).resolve().parent
# What the checkers write, and their whole output. Git ignores it, and nothing deletes it.
OUT = HERE / "out"
CORES = os.cpu_count() or 1


class CouldNotRun(Exception):
    """Says nothing about the model."""


@dataclass(frozen=True)
class Model:
    file: Path

    @property
    def name(self):
        """Such as `dimse/connection`."""
        return str(self.file.relative_to(HERE).with_suffix(""))

    def definitions(self, kind):
        """The names of all `invariant`s, for example."""
        return re.findall(rf"^ *{kind} (\w+)", self.file.read_text(), re.M)

    def tests(self):
        return [name for name in self.definitions("run") if name.endswith("Test")]

    def faults(self):
        file = self.file.with_name(f"{self.file.stem}_faults.py")
        if not file.exists():
            return {}
        spec = spec_from_file_location(file.stem, file)
        module = module_from_spec(spec)
        spec.loader.exec_module(module)
        return module.FAULTS


def find_models(names):
    """All models, or those with these names or in these folders."""
    files = sorted(file for file in HERE.rglob("*.qnt") if OUT not in file.parents)
    models = [Model(file) for file in files if re.search(r"^ *action step\b", file.read_text(), re.M)]
    for name in names:
        if not any(is_in(model, name) for model in models):
            sys.exit(f"There is no model {name}. There are: {', '.join(m.name for m in models)}")
    return [model for model in models if not names or any(is_in(model, name) for name in names)]


def is_in(model, name):
    return f"{model.name}/".startswith(f"{name.strip('/')}/")


# ---------------------------------------------------------------- Running Quint


def quint(folder, *args, env=None):
    try:
        done = subprocess.run(["quint", *args], cwd=folder, env=env, text=True, check=False,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    except FileNotFoundError as error:
        raise CouldNotRun("There is no quint here. Use `mise run model`.") from error
    return done.stdout


def failing_tests(file):
    output = quint(file.parent, "test", file.name)
    failed = re.findall(r"^ +\d+\) (\w+) failed", output, re.M)
    if not failed and " passing" not in output:
        raise CouldNotRun(output)
    return failed


def verify(file, out, workers, invariants=(), temporal=None, observation=None):
    """Tries every possible run with TLC, in the folder `out`. Returns the first thing that
    isn't true, if any, and the output, which is also in `output.txt` there."""
    what = ["--no-invariant"]
    if observation:
        what += ["--observation", observation]
    if temporal:
        what += ["--temporal", temporal]
    # With plain invariants, Quint doesn't say which one fails. Looking for a moment when one is
    # false is the same, and it does say.
    for invariant in invariants:
        what += ["--observation", f"not({invariant})"]
    # TLC and Apalache send usage statistics unless the home directory says no.
    home = OUT / "home"
    (home / ".tlaplus").mkdir(parents=True, exist_ok=True)
    (home / ".tlaplus/esc.txt").write_text("NO_STATISTICS\n")
    out.mkdir(parents=True, exist_ok=True)
    config = out / "tlc.json"
    config.write_text(json.dumps({"workers": workers, "maxHeap": "-Xmx4G"}))
    output = quint(
        out, "verify", "--backend", "tlc", "--tlc-config", str(config), "--verbosity", "3",
        # Each run needs a port of its own.
        "--server-endpoint", f"localhost:{free_port()}", str(file), *what,
        env=os.environ | {"JAVA_TOOL_OPTIONS": f'"-Duser.home={home}"'})
    (out / "output.txt").write_text(output)
    if "No error has been found" in output:
        return observation, output
    if observation and f"[observed] Observed {observation}, which" in output:
        return None, output
    if found := re.search(r"\[observed\] Observed not\((.+)\), which", output):
        return found[1], output
    if temporal and "[violation]" in output:
        return temporal, output
    raise CouldNotRun(output)


def free_port():
    # Not port 0: under load, macOS may have no such port left.
    while True:
        port = random.randrange(20000, 40000)
        with socket.socket() as probe:
            if probe.connect_ex(("localhost", port)) != 0:
                return port


def steps(output):
    """What happened in the run that TLC found, one line for each step. The values are only in
    the full output."""
    while (shorter := re.sub(r'\[(\w+) \|-> \[tag \|-> "UNIT"\]\]', r"\1", output)) != output:
        output = shorter
    found = re.findall(r"^State (\d+): <(.*?)(?: line .*)?>$", output, re.M)
    # TLC has no name for a step that is no action of its own.
    return "\n".join(f"  {number}. {what if what[0].isalpha() else 'step'}" for number, what in found)


# ---------------------------------------------------------------- What to run


def full(output, out):
    """The steps, and where the rest is."""
    return f"{steps(output)}\n  All values are in {(out / 'output.txt').relative_to(HERE.parents[1])}"


def check(models, jobs):
    """Every check of these models. Returns whether all passed."""
    checks = []
    for model in models:
        if model.tests():
            checks.append((model, "examples", {}))
        if model.definitions("invariant"):
            checks.append((model, "invariants", {"invariants": model.definitions("invariant")}))
        for kind in "temporal", "observation":
            checks += [(model, name, {kind: name}) for name in model.definitions(kind)]
    jobs = min(jobs, len(checks)) or 1
    workers = max(1, CORES // jobs)

    def run(one):
        model, what, properties = one
        if what == "examples":
            failed = failing_tests(model.file)
            return ", ".join(failed) or None, f"examples: {len(model.tests())}"
        out = OUT / model.name / what
        found, output = verify(model.file, out, workers, **properties)
        if "observation" in properties:
            if found:
                return "never true in any run", ""
            return None, f"possible after {len(steps(output).splitlines()) - 1} steps"
        if found:
            return found, full(output, out)
        situations = int(re.findall(r"(\d+) distinct states found", output)[-1])
        return None, f"{situations:,} situations"

    def title(one):
        return f"{one[0].name}: {one[1]}"

    width = max((len(title(one)) for one in checks), default=0)
    passed = True
    for one, result, seconds in in_parallel(jobs, run, checks):
        if isinstance(result, CouldNotRun):
            passed = False
            print(f"{title(one):<{width}}  COULD NOT RUN\n{result}", flush=True)
            continue
        wrong, details = result
        passed = passed and not wrong
        if wrong:
            print(f"{title(one):<{width}}  FAILED: {wrong}\n{details}".rstrip(), flush=True)
        else:
            print(f"{title(one):<{width}}  passed in {seconds:2.0f} s, {details}", flush=True)
    return passed


def check_faults(models, jobs):
    """Plants one fault at a time in a copy. Each must be caught, and each property must catch
    one: a property that never fails proves nothing."""
    planted = [(model, name, fault) for model in models for name, fault in model.faults().items()]
    jobs = min(jobs, len(planted)) or 1
    workers = max(1, CORES // jobs)

    def run(one):
        model, _, (file, old, new) = one
        out = OUT / model.name / "faults" / str(planted.index(one) + 1)
        copy = out / "copy"
        for path in HERE.rglob("*.qnt"):
            if OUT not in path.parents:
                (copy / path.relative_to(HERE)).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(path, copy / path.relative_to(HERE))
        broken = copy / model.file.parent.relative_to(HERE) / file
        text, count = re.subn(old, new, broken.read_text(), flags=re.M)
        if count != 1:
            raise CouldNotRun(f"{old} is there {count} times")
        broken.write_text(text)
        file = copy / model.file.relative_to(HERE)
        caught = failing_tests(file) if model.tests() else []
        found = None
        if invariants := model.definitions("invariant"):
            found, _ = verify(file, out / "invariants", workers, invariants)
        # These take longer, so only if nothing else noticed.
        for temporal in model.definitions("temporal") if not found and not caught else ():
            found, _ = verify(file, out / temporal, workers, temporal=temporal)
            if found:
                break
        return caught + [found] if found else caught

    passed = True
    idle = {model: {*model.tests(), *model.definitions("invariant"), *model.definitions("temporal")}
            for model in models}
    for number, ((model, name, _), caught, _) in enumerate(in_parallel(jobs, run, planted), start=1):
        if isinstance(caught, CouldNotRun):
            print(f"{model.name}: {name}: COULD NOT RUN\n{caught}", flush=True)
            passed = False
            continue
        by = ", ".join(caught) or "NOT CAUGHT"
        print(f"{number:>3} of {len(planted)}  {model.name}: {name}: {by}", flush=True)
        passed = passed and bool(caught)
        idle[model] -= set(caught)
    for model, names in idle.items():
        if not model.faults():
            print(f"{model.name}: NO FAULTS to plant. Write {model.file.stem}_faults.py")
            passed = False
        elif names:
            print(f"{model.name}: no fault made these fail: {', '.join(sorted(names))}")
            passed = False
    if passed:
        print(f"All {len(planted)} faults were caught, and every property caught one.")
    return passed


def ask(model, expression):
    out = OUT / model.name / "ask"
    found, output = verify(model.file, out, CORES, [expression])
    print(f"Not always true:\n{full(output, out)}" if found else "Always true.")


def in_parallel(jobs, run, items):
    """Yields each item with its result and its seconds, as they end."""
    def timed(item):
        start = time.monotonic()
        try:
            result = run(item)
        except CouldNotRun as error:
            result = error
        return item, result, time.monotonic() - start

    with ThreadPoolExecutor(jobs) as pool:
        # The first `verify` downloads parts of Quint, which two can't do at once.
        if items and not any(Path.home().glob(".quint/apalache-dist-*")):
            first = next((item for item in items if item[1] != "examples"), items[0])
            items = [item for item in items if item is not first]
            yield timed(first)
        for done in as_completed([pool.submit(timed, item) for item in items]):
            yield done.result()


def main():
    parser = argparse.ArgumentParser(
        prog="mise run model", description="Tries every possible run of the Quint models.")
    parser.add_argument("models", nargs="*", metavar="MODEL",
                        help="such as dimse/connection, or dimse for all in that folder. "
                             "All models, if there is none")
    what = parser.add_mutually_exclusive_group()
    what.add_argument("--faults", action="store_true",
                      help="check the models themselves: plant one fault at a time in a copy, "
                           "and see that each is caught")
    what.add_argument("--ask", metavar="EXPRESSION",
                      help="whether this is true at every moment, and if not, a short run to a "
                           "moment when it isn't. For one model, as in: dimse --ask bothDone")
    parser.add_argument("--jobs", type=int, default=max(1, CORES // 2), metavar="N",
                        help="how many to run at once. Each can take 4 GB of memory "
                             "[default: half of the cores, %(default)s here]")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be at least 1")
    models = find_models(args.models)
    try:
        if args.faults:
            passed = check_faults(models, args.jobs)
        elif args.ask:
            if len(models) != 1:
                parser.error(f"--ask needs one model of: {', '.join(m.name for m in models)}")
            ask(models[0], args.ask)
            passed = True
        else:
            passed = check(models, args.jobs)
    except CouldNotRun as error:
        sys.exit(f"{error}\nCould not run, which says nothing about the model.")
    sys.exit(not passed)


if __name__ == "__main__":
    main()
