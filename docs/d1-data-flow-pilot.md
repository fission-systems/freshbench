# D1 source-data-flow pilot

Experimental local diagnostic, not a corpus score or a claim of binary fidelity.
Run `freshbench data-flow --source source.c --output printed.c`; omit output
to record missing evidence. Files contain exactly one isolated definition each.
Caller must establish source/target correspondence and 32-bit unsigned-int ABI;
function names are not correspondence evidence.

The accepted language is deliberately closed: explicitly spelled unsigned int,
up to six named parameters (or void), initialized local declarations, assignments,
a final return, decimal U-suffixed literals, parentheses and + - * & | ^.
All operands are unsigned 32-bit, operations wrap modulo 2^32. No preprocessing,
comments, casts, signed integers, shifts, calls, memory or control flow.
No repair. Bounds are deterministic; exceeded limits are unresolved.
Copies and names disappear, commutative operands sort, noncommutative roles
remain ordered. Facts are syntactic input positions reaching return (not
semantic influence: a-a still depends syntactically on a) and unique canonical
operator subexpressions in the return slice. The latter is deliberately stricter
than a count of operators, not graph edit distance. Dead definitions are ignored.
Constant values are retained in subexpressions, but pure constant returns have
no operator facts; this track cannot prove equivalence. Empty sets have null
denominators. Unsupported source is not applicable; missing/unsupported output
on eligible source is unknown and never a perfect score.

The JSON identifies the definition and exact input hashes. Local pair only;
no pinned population, aggregation, tool ranking, or corpus publication yet.
No changes to existing metric definitions or row/cache formats.
