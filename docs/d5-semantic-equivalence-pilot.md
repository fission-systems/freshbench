# D5 static semantic equivalence pilot

Local experimental verifier, not a ranked score. Requires D1's closed C
fragment. Run `freshbench semantic-equivalence unstripped-elf --function f
--output printed.c --gcc /usr/bin/gcc`. Omit output to record missing evidence.
Caller establishes the original's normal x86-64 SysV integer ABI (no custom
calling convention or variadic function). DWARF must have one concrete
matching code range and nonvariadic C prototype with unsigned 32-bit integer
arguments and return. Scope is
machine-code behavior over all low 32-bit input patterns, not source language
definedness, source equivalence, or all machine state.

The output must pass D1's grammar with matching argument count, then is
compiled byte-for-byte as printed by GCC with the reported fixed flags.
Original linked ELF and recompiled object must have unique text symbols and
no relocations in the function. No binary is executed. The independent
instruction model accepts only register-only 32-bit MOV, ADD, SUB, AND, OR,
XOR, two-operand IMUL, LEA (low 32 bits of effective address), and final
near RET, optionally preceded by one ENDBR64 as the first instruction (a CET
landing pad that changes no register or memory); flags never read, no stores, control transfers, accesses to
callee-saved registers or reads of undefined inputs. RET assumes an ordinary
valid ABI call frame. No stack beyond RET or observable effects except
return bits; volatile state and caller-saved registers/flags are outside the
observable model. Decoder errors, extra bytes, unsupported instructions and
budget exhaustion abstain. Bounds: 512 bytes and 64 instructions, D1 expression
budget, 64 fixed-seed witness vectors plus fixed edge cases.

Symbolic expressions are exact modular 32-bit semantics. Equal canonical
expressions establish agreement for every modeled input (commutativity only).
Unequal expressions are not a proof of difference: fixed deterministic
inputs are independently replayed through a concrete instruction interpreter,
and only different return values produce a witness. No witness means unknown.
No SMT solver, memory effects, branches, calls, signed source semantics,
general equivalence theorem or full-corpus capability claim. Compiler
identity includes executable hash and version (local; not a pinned build
image). Report original and output hashes, compiled object hash, symbol,
arity, scope and definition. The hand-authored byte fixtures and GCC-compiled
fixture test arithmetic, swapped inputs, equivalent distinct code, unknown,
unsupported instructions, absent output and uninitialized state.
