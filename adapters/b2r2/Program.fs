(* B2R2 adapter for FreshBench (see adapters/README.md).

   B2R2 (https://github.com/B2R2-org/B2R2) has no C decompiler, so it takes
   part in the function-boundary track only.

   List mode is the pipeline B2R2's own front end, BinExplore, runs when it
   loads a binary (src/RearEnd/BinExplore/Program.fs), which is also what the
   library's `BinaryBrew(hdl)` does: the file format and ISA are read from the
   file; the function identification B2R2 picks for the binary (its symbols
   when they name every function, otherwise the one for its ISA) seeds the
   analysis with the function addresses the file itself gives (symbols,
   .init/.fini and their arrays, the exception table's frames, the entry
   point and, per ISA, what a stripped binary keeps); and
   `CFGRecovery(isa, CFGRecoveryOptions.Default)` (no SSA, B2R2's default
   tail-call heuristic, every function) recovers the CFGs and the functions
   they call. No option is changed and no address is given.

   The functions listed are the ones B2R2 does not mark external (BinExplore's
   function list of the binary; the external ones are import stubs). `end` is
   one past the highest byte of the function's basic blocks, or null when it
   has none. *)
module FreshBench.B2r2Adapter

open System
open System.Diagnostics
open System.IO
open System.Text.Json
open System.Threading
open B2R2
open B2R2.FrontEnd
open B2R2.FrontEnd.BinFile
open B2R2.MiddleEnd
open B2R2.MiddleEnd.ControlFlowAnalysis
open B2R2.MiddleEnd.ControlFlowAnalysis.Strategies

let private noDecompiler =
  "b2r2: B2R2 has no C decompiler; it takes part in the boundary track only"

/// The process' stderr, which carries the adapter's messages only: the
/// harness keeps the end of it as a failed binary's error.
let private stderrWriter = Console.Error

/// (`open B2R2` brings its own `eprintfn`, which prints to stdout.)
let private warn (message: string) =
  stderrWriter.WriteLine("b2r2 adapter: " + message)

/// B2R2 0.10.1 could stop for good without exiting: an exception thrown while
/// it scanned basic blocks (on AArch64 binaries: ARM64 `GetNextInstrAddrs` was
/// not implemented) was lost in a task nobody awaited, and the CFG worker
/// waited for blocks that never came. 0.11.0 records such failures instead
/// (`RecoveryFailures`), but a process that uses no more CPU still cannot
/// finish, so it is reported as the failure it is instead of holding its slot
/// until the harness' timeout. A run that is working uses far more than
/// `stallCpu` in any `stallWindow`, also on a loaded machine.
let private stallWindow = TimeSpan.FromSeconds 60.0

let private stallCpu = TimeSpan.FromSeconds 0.5

let private failWhenStalled () =
  let watch () =
    use proc = Process.GetCurrentProcess()
    let mutable before = proc.TotalProcessorTime
    while true do
      Thread.Sleep stallWindow
      proc.Refresh()
      let now = proc.TotalProcessorTime
      if now - before < stallCpu then
        warn (sprintf "B2R2 stopped without finishing (under %gs of CPU in \
                       %gs)" stallCpu.TotalSeconds stallWindow.TotalSeconds)
        exit 3
      before <- now
  Thread(watch, IsBackground = true).Start()

let private recover (path: string) =
  (* BinExplore's default ISA; the ELF header overrides it *)
  let isa = ISA Architecture.Intel
  let hdl = BinHandle.LoadFile(path, isa, None)
  if hdl.File.Format <> FileFormat.ELFBinary then
    failwithf "%s: not read as an ELF file" path
  let exnInfo = ExceptionInfo hdl
  let options = CFGRecoveryOptions.Default
  let strategy = CFGRecovery(hdl.ISA, options) :> ICFGBuildingStrategy<_, _>
  BinaryBrew(hdl, exnInfo, strategy)

/// One past the highest byte of the function's blocks. Abstract blocks stand
/// for callees and hold no bytes of this function.
let private tryEnd (fn: Function) =
  fn.CFG.Vertices
  |> Array.choose (fun v ->
    let bbl = v.VData.Internals
    if bbl.IsAbstract then None else Some bbl.Range.Max)
  |> function
    | [||] -> None
    | maxima -> Some(Array.max maxima + 1UL)

let private writeLine (out: TextWriter) (write: Utf8JsonWriter -> unit) =
  use buf = new MemoryStream()
  do
    use json = new Utf8JsonWriter(buf)
    json.WriteStartObject()
    write json
    json.WriteEndObject()
  out.Write(Text.Encoding.UTF8.GetString(buf.ToArray()))
  out.Write('\n')

let private listFunctions (binary: string) (outPath: string) =
  (* B2R2 builds CFGs with ProcessorCount / 2 workers: with one processor it
     has none, and would report no function at all without failing *)
  if Environment.ProcessorCount < 2 then
    failwith "B2R2 needs at least 2 processors (it starts ProcessorCount / 2 \
              workers)"
  (* B2R2's own messages and the stack traces of the exceptions it catches,
     written by several workers in no fixed order, go to stdout with its
     progress lines *)
  Console.SetError Console.Out
  failWhenStalled ()
  let brew = recover binary
  let functions =
    brew.Functions.Sequence
    |> Seq.filter (fun fn -> not fn.IsExternal)
    |> Seq.sortBy (fun fn -> fn.EntryPoint)
    |> Seq.toArray
  use out = new StreamWriter(outPath)
  for fn in functions do
    writeLine out (fun json ->
      json.WriteString("start", sprintf "0x%x" fn.EntryPoint)
      match tryEnd fn with
      | Some e -> json.WriteString("end", sprintf "0x%x" e)
      | None -> json.WriteNull "end")

/// B2R2 decompiles nothing: every requested address is answered, as written,
/// with no code.
let private decompile (addresses: string) (outPath: string) =
  let requests =
    File.ReadAllLines addresses
    |> Array.map (fun l -> l.Trim())
    |> Array.filter (fun l -> l <> "")
  use out = new StreamWriter(outPath)
  for address in requests do
    writeLine out (fun json ->
      json.WriteString("address", address)
      json.WriteNull "code"
      json.WriteString("error", noDecompiler))

let rec private parse (listMode, opts) = function
  | [] -> listMode, opts
  | "--list-functions" :: rest -> parse (true, opts) rest
  | ("--binary" | "--addresses" | "--elf-base" | "--out" as k) :: v :: rest ->
    parse (listMode, Map.add k v opts) rest
  | arg :: _ -> failwithf "unknown or incomplete argument: %s" arg

[<EntryPoint>]
let main argv =
  try
    let listMode, opts = parse (false, Map.empty) (List.ofArray argv)
    let required k =
      match Map.tryFind k opts with
      | Some v -> v
      | None -> failwithf "%s is required" k
    (* B2R2 reads ELF files at their own virtual addresses, so --elf-base
       needs no translation *)
    let binary = required "--binary"
    let out = required "--out"
    required "--elf-base" |> ignore
    if listMode then listFunctions binary out
    else decompile (required "--addresses") out
    0
  with e ->
    warn (sprintf "%s: %s" (e.GetType().Name) e.Message)
    Console.Out.WriteLine(string e)
    1
