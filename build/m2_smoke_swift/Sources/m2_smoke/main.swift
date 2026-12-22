// The image check's program (build/m2_swift.py smoke). It is built, never run.
import CSmoke

protocol Shape {
    func area() -> Int
}

struct Square: Shape {
    var side: Int
    func area() -> Int { side * side }
}

func total<T: Shape>(_ shapes: [T]) -> Int {
    shapes.reduce(0) { $0 + $1.area() }
}

func pick(_ values: [Int]) -> Int {
    var best = 0
    for v in values where v > best {
        best = v
    }
    return best
}

let n = CommandLine.arguments.count
let squares = (0..<n).map { Square(side: $0) }
print(total(squares), Int(csmoke_add(Int32(pick([n, 3, 1])), 2)))
