"""Checks the model of the DICOM connection. Run it with `mise run model`.

Without arguments: compares the model with the spec, then tries every possible run.
With `faults`: plants one fault at a time in a copy. Each must be caught, and each property
must catch one. Takes about 5 minutes.

With an expression: whether it is true at every moment, and if not, a short run to a moment
when it isn't. For example, what the release timeout is for:

    mise run model 'eachMovesOn(OWN.exclude(Set(ReleaseTimeout)))'
"""

import json
import os
import random
import re
import socket
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from faults import FAULTS

HERE = Path(__file__).resolve().parent
SPEC = HERE.parents[2] / "docs/dev/dimse/connection.md"

# ---------------------------------------------------------------- Comparing with the spec

# The names in the model, by the numbers and sentences of the spec.
EVENTS = {
    1: "Open", 2: "TcpIsOpen", 3: "Got(AssociateAc)", 4: "Got(AssociateRj)", 5: "TcpComesIn",
    6: "Got(AssociateRq)", 7: "Accept", 8: "Reject", 9: "SendData", 10: "Got(Data)",
    11: "AskRelease", 12: "Got(ReleaseRq)", 13: "Got(ReleaseRp)", 14: "AnswerRelease",
    15: "Abort", 16: "Got(AbortPdu)", 17: "TcpClosed", 18: "TimerRanOut", 19: "Got(InvalidPdu)",
}
STEPS = {
    "Open a TCP connection": "Dial",
    "Accept the TCP connection": "TakeConnection",
    "Close the connection": "Close",
    "Start the timer": "StartTimer",
    "Start the timer, or start it again if it runs": "StartTimer",
    "Stop the timer": "StopTimer",
    "Stop the timer if it runs": "StopTimer",
    "Send the A-ASSOCIATE-RQ": "Send(AssociateRq)",
    "Send the A-ASSOCIATE-AC": "Send(AssociateAc)",
    "Send the A-ASSOCIATE-RJ": "Send(AssociateRj)",
    "Send the P-DATA-TF": "Send(Data)",
    "Send an A-RELEASE-RQ": "Send(ReleaseRq)",
    "Send an A-RELEASE-RP": "Send(ReleaseRp)",
    "Send an A-ABORT": "Send(AbortPdu)",
    "Send an A-ABORT with source 0": "Send(AbortPdu)",
    "Send an A-ABORT with source 2": "Send(AbortPdu)",
    "Tell: accepted": "Tell(AcCame)",
    "Tell: rejected": "Tell(Rejected)",
    "Tell: data came": "Tell(DataCame)",
    "Tell: the other side asks for a release": "Tell(ReleaseAsked)",
    "Tell: the other side asks for a release too": "Tell(ReleaseAsked)",
    "Tell: released": "Tell(Released)",
    "Tell: aborted by our side": "Tell(Aborted)",
    "Tell: aborted, and by whom, which is the source in the A-ABORT": "Tell(Aborted)",
    "Tell: the connection broke": "Tell(Broke)",
    "Ignore the PDU": None,
    # AE-6
    "If this code can handle the request, tell: a request came": "Tell(RequestCame)",
}
# The two actions that depend on more than state and event, as the spec says it.
OTHER_VERSION = "If not, send an A-ASSOCIATE-RJ and start the timer"
TWO_WAYS = {"AE-6": "AE-6, other version", "AR-8": "AR-8, as acceptor"}


def compare_with_spec():
    """Every cell and every action of the spec must be the same in the model."""
    spec = SPEC.read_text()
    commands = "STATE_TABLE\nACTION_TABLE\n"
    told = quint(HERE, "-r", "state_machine.qnt::state_machine", "--quiet", stdin=commands)
    table = {
        event: re.findall(r'"([^"]+)"', row)
        for event, row in re.findall(r"(\w+(?:\(\w+\))?) ->\s*\[([^\]]*)\]", told)
    }
    actions = {
        name: (re.findall(r"\w+(?:\(\w+\))?", steps), int(state))
        for name, steps, state in re.findall(
            r'"([^"]+)" ->\s*\{\s*do:\s*\[([^\]]*)\],\s*next:\s*(\d+)\s*\}', told)
    }

    expected = {}
    for name, text, state in re.findall(r"^\| ([A-Z]{2}-\d+) +\| (.+?) +\| (Sta.+?) +\|$", spec, re.M):
        sentences = text.split(". ")
        states = [int(number) for number in re.findall(r"Sta(\d+)", state)]
        if name == "AE-6":
            assert sentences.pop() == OTHER_VERSION
            expected[TWO_WAYS[name]] = (["StopTimer", "Send(AssociateRj)", "StartTimer"], states[1])
        steps = [STEPS[sentence] for sentence in sentences]
        expected[name] = ([step for step in steps if step], states[0])
        if name == "AR-8":
            expected[TWO_WAYS[name]] = (steps, states[1])
    assert len(expected) == 28 + 2, "the spec's list of actions has changed its form"
    wrong = [f"{name}: {expected.get(name)} in the spec, {actions.get(name)} in the model"
             for name in expected.keys() | actions.keys() if expected.get(name) != actions.get(name)]

    rows = re.findall(r"^\| \*\*(\d+)\*\* [^|]*\|(.+)\|$", spec, re.M)
    cells = filled = 0
    for number, row in rows:
        mine = table.pop(EVENTS[int(number)])
        row = [cell.strip() for cell in row.split("|")]
        assert len(row) == len(mine) == 13
        for state, (cell, name) in enumerate(zip(row, mine), start=1):
            cells += 1
            # The cell repeats the next state, which the model has only once, with the action.
            full = "" if name == "-" else f"{name} {actions[name][1]}"
            if name in TWO_WAYS:
                full += f" or {actions[TWO_WAYS[name]][1]}"
            filled += full != ""
            if cell != full:
                wrong.append(f"event {number}, Sta{state}: {cell!r} in the spec, {full!r} in the model")
    assert cells == 247 and not table, "the spec's table has changed its form"
    if wrong:
        sys.exit("The model differs from the spec:\n  " + "\n  ".join(sorted(wrong)))
    print(f"The model has the spec's {cells} cells, {filled} of them filled, and its 28 actions.")


# ---------------------------------------------------------------- Running Quint


def quint(folder, *args, stdin=None, env=None):
    done = subprocess.run(["quint", *args], cwd=folder, input=stdin, env=env, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    return done.stdout


def free_port():
    # Not port 0: under load, macOS may have no such port left.
    while True:
        port = random.randrange(20000, 40000)
        with socket.socket() as probe:
            if probe.connect_ex(("localhost", port)) != 0:
                return port


def verify(model, invariants=(), temporal=None):
    """Tries every run with TLC, for some invariants, or else all, or for one temporal
    property. Returns what doesn't hold, if anything, and the output."""
    what = ["--no-invariant"]
    if temporal:
        what += ["--temporal", temporal]
    else:
        # With plain invariants, Quint doesn't say which one fails. Looking for a situation
        # where one is false is the same, and it does say.
        text = (model / "connection.qnt").read_text()
        for invariant in invariants or re.findall(r"^  invariant (\w+)", text, re.M):
            what += ["--observation", f"not({invariant})"]
    with tempfile.TemporaryDirectory() as scratch:
        # TLC and Apalache send usage statistics unless the home directory says no.
        home = Path(scratch, "home")
        (home / ".tlaplus").mkdir(parents=True)
        (home / ".tlaplus/esc.txt").write_text("NO_STATISTICS\n")
        config = Path(scratch, "tlc.json")
        config.write_text(json.dumps({"workers": 2, "maxHeap": "-Xmx4G"}))
        output = quint(
            scratch, "verify", "--backend", "tlc", "--tlc-config", str(config), "--verbosity", "3",
            # Each run needs a port of its own.
            "--server-endpoint", f"localhost:{free_port()}", str(model / "connection.qnt"), *what,
            env=os.environ | {"JAVA_TOOL_OPTIONS": f"-Duser.home={home}"})
    if "No error has been found" in output:
        return None, output
    if found := re.search(r"\[observed\] Observed not\((.+)\), which", output):
        return found[1], output
    if temporal and "[violation]" in output:
        return temporal, output
    sys.exit(f"{output}\nQuint failed, which says nothing about the model.")


def test(model):
    """Runs the tests in the model. Returns the names of those that failed."""
    output = quint(model, "test", "connection.qnt")
    failed = re.findall(r"^ +\d+\) (\w+) failed", output, re.M)
    if not failed and " passing" not in output:
        sys.exit(output)
    return failed


def short_trace(output):
    """The run that TLC found, one line for each step."""
    unit = r'\[(\w+) \|-> \[tag \|-> "UNIT"\]\]'
    while re.search(unit, output):
        output = re.sub(unit, r"\1", output)
    output = re.sub(r"\[(\w+) \|-> (\w+)\]", r"\1(\2)", output)

    def side(role, state):
        fields = re.search(role + r" :>\s*\[(.*?) \]", state, re.S)[1]
        value = dict(re.findall(r"(\w+) \|->\s*(<<.*?>>|\w+)", fields, re.S))
        timer = ", timer" if value["timer"] == "TRUE" else ""
        unread = re.sub(r"\s+", " ", value["sent"].strip("<> \n"))
        return f"Sta{value['state']} {value['program']}{timer}" + (f", sent {unread}" if unread else "")

    lines = [("", "Requester", "Acceptor")]
    for step, state in re.findall(r"^State \d+: <(.*?)(?: line .*?)?>$(.*?)(?=^State |^\d+ states|\Z)",
                                  output, re.S | re.M):
        step = re.sub(r"^happens\((\w+),(.*)\)$", r"\1: \2", step)
        lines.append((step, side("Requester", state), side("Acceptor", state)))
    widths = [max(len(line[column]) for line in lines) for column in (0, 1)]
    return "\n".join(f"  {step:<{widths[0]}}  {requester:<{widths[1]}}  {acceptor}"
                     for step, requester, acceptor in lines)


def check():
    compare_with_spec()
    if failed := test(HERE):
        sys.exit(f"Failed: {', '.join(failed)}. See `quint test connection.qnt`.")
    print("The example runs work.")
    for temporal in (None, "everyConnectionEnds"):
        found, output = verify(HERE, temporal=temporal)
        if found:
            sys.exit(f"{found} is not always true:\n{short_trace(output)}")
    states = re.findall(r"(\d+) distinct states found", output)[-1]
    print(f"All invariants hold, and every connection ends. Tried all {states} situations.")


def plant(fault):
    """Returns what caught the fault."""
    file, old, new = fault
    with tempfile.TemporaryDirectory() as copy:
        copy = Path(copy)
        for name in ("state_machine.qnt", "connection.qnt"):
            text = (HERE / name).read_text()
            if name == file:
                text, count = re.subn(old, new, text, flags=re.M)
                assert count == 1, f"{old} is there {count} times"
            (copy / name).write_text(text)
        caught = test(copy)
        found, _ = verify(copy)
        if not found and not caught:
            found, _ = verify(copy, temporal="everyConnectionEnds")
        return caught + [found] if found else caught


def check_faults():
    # First without a fault. That also lets Quint download its parts before two run at once.
    check()
    with ThreadPoolExecutor(max_workers=2) as pool:
        results = dict(zip(FAULTS, pool.map(plant, FAULTS.values())))
    for what, caught in results.items():
        print(f"{what:<58} {', '.join(caught) or 'NOT CAUGHT'}")
    text = (HERE / "connection.qnt").read_text()
    properties = re.findall(r"^  (?:invariant|temporal|run) (\w+)(?<!connects)\b", text, re.M)
    idle = set(properties) - {name for caught in results.values() for name in caught}
    if idle or not all(results.values()):
        sys.exit(f"Some faults weren't caught, or no fault made these fail: {sorted(idle)}")
    print(f"All {len(results)} faults were caught, and all {len(properties)} properties failed once.")


if __name__ == "__main__":
    if sys.argv[1:] == ["faults"]:
        check_faults()
    elif sys.argv[1:]:
        found, output = verify(HERE, sys.argv[1:])
        print(f"{found} is not always true:\n{short_trace(output)}" if found else "Always true.")
    else:
        check()
