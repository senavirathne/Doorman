"""What a test finds out: a line for each check, and at the end which ones have failed."""

import sys

failed = []


def title(text):
    print(f"\n== {text}", flush=True)


def check(what, is_right):
    print(f"{'ok    ' if is_right else 'FAILED'}  {what}", flush=True)
    if not is_right:
        failed.append(what)


def finish():
    print(f"\n{len(failed)} failed")
    for what in failed:
        print(f"        {what}")
    sys.exit(bool(failed))
