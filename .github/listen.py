"""Reads tcpdump's lines, and ends as soon as the network looks dead: several questions in a row without any answer.
listen.py <own address>"""
import re, sys

own = sys.argv[1] + "."
asked = {}  # what hasn't been answered yet, with the time of its first packet
last_answer = 0.0


def seconds(clock):
    hours, minutes, rest = clock.split(":")
    return int(hours) * 3600 + int(minutes) * 60 + float(rest)


for line in sys.stdin:
    match = re.match(r"(\S+) IP (\S+) > (\S+): (.*)", line)
    if not match:
        continue
    now, source, target, what = seconds(match[1]), match[2], match[3], match[4]
    if source.startswith(own):
        if re.match(r"Flags \[S[EW]*\]", what) or target.endswith(".53"):
            asked.setdefault((source, target), now)
    elif asked.pop((target, source), None) is not None:
        last_answer = now
    waiting = {target for (_, target), since in asked.items() if 3 <= now - since < 20}
    questions = sum(1 for since in asked.values() if 3 <= now - since < 20)
    # An address that doesn't exist, as in some checks, isn't enough.
    if questions >= 3 and now - last_answer > 5 and (len(waiting) >= 2 or any(place.endswith(".53") for place in waiting)):
        print(f"DEAD {match[1]}: {questions} questions without an answer, to {', '.join(sorted(waiting)[:6])}", flush=True)
        break
