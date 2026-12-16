# D2 declared type layout pilot

Local experiment (not a ranked score). Run
`freshbench type-layout unstripped-elf --entry DECIMAL_ADDRESS` to inspect
independent DWARF truth. Add `--output printed.c --evidence claim.json` to
compare a native layout claim. No C text type extraction.

First declared pointer argument only, linked little-endian x86/x86-64 ELF,
C CU and unique concrete subprogram DIE at the entry. Void/integer return;
no variadic/hidden structure return, ambiguous entry or unresolved DIE.
Supported pointee is a nonempty fixed struct of nonoverlapping byte-aligned
integer members (8/16/32/64 bits, signedness known), nested structs and single
rank fixed arrays. Typedefs and qualifiers may resolve within the CU.
Unions, bitfields, dynamic/flexible arrays, cross-CU references and pointer
members are not modeled. Missing/unsupported truth is not applicable.
The metric is declared layout recovery, not evidence that every field is used.

Claim JSON contains binary_sha256, code_sha256, entry (integer), arg_index
(0), layout and evidence (existing LineMap/Variable contract). Layout:
`{"kind":"struct","bits":64,"fields":[{"offset_bits":0,"layout":{"kind":"integer","bits":32,"signed":true}}]}`.
Arrays use kind=array, count, element. A struct field includes the entire
recursive layout; field order is normalized, names and implicit padding ignored.
Argument evidence requires one arg_index=0 pointer variable of ABI pointer
size with validated instruction addresses, and a valid line mapping.
Mapping validation establishes address membership, not proof of the claimed
argument association. Claims are tool evidence, not ground truth.

Total struct size agreement and field precision/recall are separate.
A wrong nested layout loses its enclosing top-level field. Missing or
invalid evidence on an eligible target is unknown. No aggregate ranking,
no corpus pin or tool adapter capability is introduced. The report hashes
the inputs and names the DIE and metric definition. Compiler fixture is
compiled only, never executed.
