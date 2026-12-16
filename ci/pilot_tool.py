"""How a pilot E2E runner (ci/cpp_pilot_e2e.py, ci/go_pilot_e2e.py) has `freshbench decompile`
run the tool: Fission through its built-in path (`--fission-cli`, `--resource-root`), as
evaluate.yml does, and every other tool through its adapter command. Exactly one of the two is
given, and it must fit the tool; anything else is refused before the runner does anything."""
from pathlib import Path
import argparse


def tool_args(args):
    """The `decompile` arguments that run `args.tool`, or ValueError."""
    fission = (getattr(args, "fission_cli", None), getattr(args, "resource_root", None))
    adapter = getattr(args, "adapter", None)
    if args.tool == "fission":
        if adapter or not all(fission):
            raise ValueError("fission runs through --fission-cli and --resource-root, not an adapter")
        return ["--fission-cli", fission[0], "--resource-root", fission[1]]
    if any(fission) or not adapter:
        raise ValueError(f"{args.tool} runs through its --adapter command")
    return ["--adapter", *adapter]


def add_arguments(parser):
    """The runner's tool options; `--adapter` takes the rest of the command line, so it is last."""
    parser.add_argument("--fission-cli", type=Path, help="fission_cli (tool fission only)")
    parser.add_argument("--resource-root", type=Path, help="Fission's utils directory (tool fission only)")
    parser.add_argument("--adapter", nargs=argparse.REMAINDER, help="adapter command (every other tool); last")


def check(parser, args):
    """parser.error unless the limits are positive and the tool options fit the tool."""
    if min(args.jobs, args.binary_timeout, args.function_timeout) < 1:
        parser.error("positive limits required")
    try:
        tool_args(args)
    except ValueError as e:
        parser.error(str(e))
