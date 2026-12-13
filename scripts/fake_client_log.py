"""Writes lines in the format of the game's logs/Client.txt, stamped with the
time now, so the log reader (`poe2-pricer log`) can be tried without the game.

    python scripts/fake_client_log.py --out <scratch>/Client.txt
    poe2-pricer log --file <scratch>/Client.txt --follow     # in another terminal
    python scripts/fake_client_log.py --out <scratch>/Client.txt --every 1.5
    python scripts/fake_client_log.py --out <scratch>/Client.txt --say ": Trade accepted."
    python scripts/fake_client_log.py --out <scratch>/Client.txt --lines my-lines.txt

Without `--say` or `--lines` it plays a short session: the game starting, a
town, an area, a level up, a quest reward, a whisper to buy an item, a
trade, a death. Each message is written as the game writes it:
`YYYY/MM/DD HH:MM:SS <ms> <hex> [LEVEL Client <pid>] <message>`. A message
starting with `DEBUG ` is written at that level (area generation is DEBUG).
Lines are appended, so a `--follow` already running sees them. The names
are made up.

Put the file outside the repository (the session's scratchpad).
"""
import argparse
import random
import sys
import time
from datetime import datetime
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
PID = 4242

SESSION = [
    "!***** LOG FILE OPENING *****",
    "[HTTP2] Using backend: cURL",
    'DEBUG Generating level 15 area "G1_town" with seed 1',
    "[SCENE] Set Source [Clearfell Encampment]",
    "[LOADING SCREEN] (Clearfell Encampment) Duration = 3.2 seconds",
    "Renly: You're back! Good.",
    'DEBUG Generating level 3 area "G1_2" with seed 77',
    "[SCENE] Set Source [Clearfell]",
    ": ExampleHero (Mercenary) is now level 4",
    ": ExampleHero has received +30 to [Spirit|Spirit].",
    ": You have received 2 Passive Skill Points.",
    "@From SomeBuyer: Hi, I would like to buy your Phoenix Nail Prismatic Ring listed for "
    '3 divine in Standard (stash tab "~price 3 divine"; position: left 1, top 3)',
    "@To SomeBuyer: sure, inviting",
    'DEBUG Generating level 15 area "G1_town" with seed 1',
    "[SCENE] Set Source [Clearfell Encampment]",
    ": SomeBuyer has joined the area.",
    ": Trade accepted.",
    ": SomeBuyer has left the area.",
    'DEBUG Generating level 80 area "MapSpiderWoods" with seed 1949854833',
    ": ExampleHero has been slain.",
]


def stamp(message: str) -> str:
    now = datetime.now()
    day = now.strftime("%Y/%m/%d %H:%M:%S")
    if message.startswith("!"):
        return f"{day} {message[1:]}"
    level = "INFO"
    if message.startswith("DEBUG "):
        level, message = "DEBUG", message[len("DEBUG "):]
    ms = int(time.monotonic() * 1000) % 1_000_000_000
    return f"{day} {ms} {random.getrandbits(32):08x} [{level} Client {PID}] {message}"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--out", type=Path, required=True, help="the Client.txt to append to")
    ap.add_argument("--say", action="append", default=[],
                    help="a message to write (again for more); `DEBUG ` first for that level")
    ap.add_argument("--lines", type=Path, help="a file of messages, one a line")
    ap.add_argument("--every", type=float, default=0.0, help="seconds between lines")
    a = ap.parse_args()

    out = a.out.resolve()
    if out == REPO or REPO in out.parents:
        sys.exit("put --out outside the repository")
    messages = list(a.say)
    if a.lines:
        messages += [l for l in a.lines.read_text(encoding="utf-8").splitlines() if l.strip()]
    if not messages:
        messages = SESSION
    out.parent.mkdir(parents=True, exist_ok=True)
    for i, message in enumerate(messages):
        if i and a.every:
            time.sleep(a.every)
        line = stamp(message)
        # The game writes CRLF; append and flush each line, as it does.
        with out.open("a", encoding="utf-8", newline="") as f:
            f.write(line + "\r\n")
        print(line)


if __name__ == "__main__":
    main()
