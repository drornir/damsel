"""Faults to plant in the model, one at a time. Each must be caught, and each property must
catch one: a property that never fails proves nothing.

Two faults that only the comparison with the spec would notice, so they aren't here:

- AA-7 without its A-ABORT. Nothing depends on it, because we already said our last word.
- AA-6 or AA-7 starting the timer again. Then a hostile side that sends forever could hold us
  in Sta13. In the model, every side stops sending at some point.
"""

import re


def action(name, steps, state):
    """Another list of things to do, or another next state."""
    after = f'    "{name}" -> {{ do: [{steps}], next: {state} }},'
    return "state_machine.qnt", rf'^    "{name}" +-> .*$', after


def cell(event, state, name):
    """Another action in one cell of the state table."""
    before = rf'^(    {re.escape(event)} +-> \[(?:"[^"]+", *){{{state - 1}}})"[^"]+"'
    return "state_machine.qnt", before, rf'\g<1>"{name}"'


def swap(old, new, file="connection.qnt"):
    return file, re.escape(old), new.replace("\\", r"\\")


FAULTS = {
    # Both ask for the release at once.
    "AR-8: the requester goes to Sta10 too, so both wait": action("AR-8", "Tell(ReleaseAsked)", 10),
    "AR-8: the acceptor goes to Sta9 too": action("AR-8, as acceptor", "Tell(ReleaseAsked)", 9),
    "AR-8: the roles are swapped": swap("role == Acceptor", "role == Requester", "state_machine.qnt"),
    "AR-9: to Sta13 instead of Sta11": action("AR-9", "Send(ReleaseRp)", 13),
    "AR-10: to Sta13, without answering": action("AR-10", "Tell(Released)", 13),
    "An answer in Sta10 ends the association": cell("Got(ReleaseRp)", 10, "AR-3"),
    # Release.
    "AR-3: doesn't close": action("AR-3", "Tell(Released)", 1),
    "AR-3: waits in Sta13 instead of closing": action("AR-3", "Tell(Released), StartTimer", 13),
    "AR-4: no timer": action("AR-4", "Send(ReleaseRp)", 13),
    "AR-4: closes at once": action("AR-4", "Send(ReleaseRp), Close", 1),
    "AR-4: sends no answer": action("AR-4", "StartTimer", 13),
    "AR-6: drops the data": action("AR-6", "", 7),
    "DT-2: drops the data": action("DT-2", "", 6),
    "Data in Sta7 is called unexpected": cell("Got(Data)", 7, "AA-8"),
    "Data may be sent in Sta7": cell("SendData", 7, "DT-1"),
    # Opening.
    "AE-4: doesn't close": action("AE-4", "Tell(Rejected)", 1),
    "AE-5: no timer": action("AE-5", "TakeConnection", 2),
    "AE-6: doesn't stop the timer": action("AE-6", "Tell(RequestCame)", 3),
    "AE-6: no timer after a rejection": action("AE-6, other version", "StopTimer, Send(AssociateRj)", 13),
    "AE-8: sends an A-ABORT instead": action("AE-8", "Send(AbortPdu), StartTimer", 13),
    "AE-8: sends no rejection": action("AE-8", "StartTimer", 13),
    # Aborts and broken connections.
    "AA-1: no timer": action("AA-1", "Send(AbortPdu)", 13),
    "AA-1: sends no A-ABORT": action("AA-1", "StartTimer", 13),
    "AA-2: doesn't close": action("AA-2", "StopTimer", 1),
    "AA-2: doesn't stop the timer": action("AA-2", "Close", 1),
    "AA-3: doesn't close": action("AA-3", "Tell(Aborted)", 1),
    "AA-6: closes instead of ignoring": action("AA-6", "StopTimer, Close", 1),
    "AA-8: sends no A-ABORT": action("AA-8", "Tell(Aborted), StartTimer", 13),
    "AA-8: no timer": action("AA-8", "Send(AbortPdu), Tell(Aborted)", 13),
    "AA-8: the association goes on": action("AA-8", "Send(AbortPdu)", 6),
    "An A-ABORT in Sta11 is ignored": cell("Got(AbortPdu)", 11, "AA-6"),
    "An A-RELEASE-RQ in Sta13 is taken": cell("Got(ReleaseRq)", 13, "AR-2"),
    "A close in Sta8 is an empty cell": cell("TcpClosed", 8, "-"),
    "The timer does nothing in Sta13": cell("TimerRanOut", 13, "-"),
    "The timer in Sta13 starts again, forever": swap(
        'if (name == "ignore"',
        'if (state == 13 and event == TimerRanOut) { do: [StartTimer], next: 13 }'
        ' else if (name == "ignore"', "state_machine.qnt"),
    # Something isn't told.
    "AE-3: doesn't tell": action("AE-3", "", 6),
    "AR-2: doesn't tell": action("AR-2", "", 8),
    "AR-8: doesn't tell": action("AR-8", "", 9),
    "AR-10: doesn't tell": action("AR-10", "", 12),
    "AA-3: doesn't tell": action("AA-3", "Close", 1),
    "AA-4: doesn't tell": action("AA-4", "", 1),
    "AA-8: doesn't tell": action("AA-8", "Send(AbortPdu), StartTimer", 13),
    # The driver.
    "The driver hands in PDUs after we closed": swap(
        "| Got(_) => me.socket == Connected", "| Got(_) => me.socket != Unused"),
    "A connection opens after we gave up": swap(
        "| TcpIsOpen => me.socket == Dialing",
        "| TcpIsOpen => me.socket == Dialing or me.socket == Closed"),
    "The driver sees a close before the PDUs that came first": swap(
        "other.socket == Closed and other.sent == [],", "other.socket == Closed,"),
    "The driver leaves our end open after a close": swap(
        "| TcpClosed => { ...side, socket: Closed }", "| TcpClosed => side"),
    "The driver loses PDUs": swap(
        "{ ...other, sent: other.sent.tail() }", "{ ...other, sent: [] }"),
    # A timeout is missing.
    "No ARTIM timer": swap("countOn(Artim)", "false"),
    "No connect timeout": swap("4 -> ConnectTimeout, ", ""),
    "No timeout for the answer to our request": swap("5 -> AnswerTimeout, ", ""),
    "No idle timeout": swap("6 -> IdleTimeout,", ""),
    "No release timeout in Sta7": swap("7 -> ReleaseTimeout, ", ""),
    "No release timeout in Sta10": swap("10 -> ReleaseTimeout, ", ""),
    "No release timeout in Sta11": swap(", 11 -> ReleaseTimeout", ""),
    "Our program never answers a release": swap(
        "| AnswerRelease => countOn(ProgramAnswers)", "| AnswerRelease => false"),
}
