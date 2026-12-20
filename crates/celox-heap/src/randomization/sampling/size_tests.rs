use super::*;

// A one-bit gate and a queue of up to three bits.
fn program(cyclic: bool, constraints: Vec<Expr>) -> Program {
    Program {
        fields: vec![Field {
            offset: 0,
            width: 1,
            random: true,
            domain: Vec::new(),
            cyclic,
            four_state: false,
        }],
        arrays: vec![Array {
            offset: 8,
            layout: crate::containers::parameter(1, true, 0, 1, 3, false, false, false),
            width: 1,
            random: true,
            domain: Vec::new(),
            record_width: 0,
            record_four_state: false,
        }],
        constraints,
        ..Program::default()
    }
}

fn binary(op: &str, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: op.into(),
        left: Box::new(left),
        right: Box::new(right),
        signed: false,
    }
}

// Force a separate size solve with exactly one completion per length.
fn zero_elements() -> Expr {
    Expr::Foreach {
        array: 0,
        body: Box::new(binary(
            "==",
            Expr::Element {
                level: 0,
                member: None,
                width: 1,
            },
            Expr::Literal(1, 0),
        )),
    }
}

fn draw(heap: &mut Heap, object: Handle, program: &Program) -> (u64, u64) {
    assert!(heap.randomize_object(object, program, false));
    let queue = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
    (heap.load(object, 0, 1), heap.sequence_len(queue) as u64)
}

#[test]
fn solve_before_size_pins_the_gate_through_the_element_solve() {
    let program = program(
        false,
        vec![
            Expr::SolveBefore {
                before: vec![Expr::Field(0)],
                after: vec![Expr::Size(0)],
            },
            binary("<=", Expr::Size(0), Expr::Literal(32, 1)),
            binary(
                "||",
                binary("==", Expr::Field(0), Expr::Literal(1, 0)),
                binary("==", Expr::Size(0), Expr::Literal(32, 0)),
            ),
            zero_elements(),
        ],
    );
    let mut heap = Heap::new();
    let object = heap.new_object(1, 16);
    let mut stream = heap.clone();
    for _ in 0..16 {
        // With gate 1 only the empty queue is legal. Gate 0 has two lengths.
        let gate = stream.random_object(object) & 1;
        let length = if gate == 1 {
            0
        } else {
            stream.random_object(object) & 1
        };
        assert_eq!(draw(&mut heap, object, &program), (gate, length));
    }
    assert_eq!(heap.random_object(object), stream.random_object(object));
}

#[test]
fn cyclic_gate_restricts_the_size_before_solving_elements() {
    let gate = Expr::Resize {
        value: Box::new(Expr::Field(0)),
        width: 32,
        signed: false,
    };
    let program = program(
        true,
        vec![
            binary("==", Expr::Size(0), binary("+", Expr::Literal(32, 1), gate)),
            zero_elements(),
        ],
    );
    // Identical streams, opposite remaining entries. Neither cycle can restart yet.
    for consumed in [0, 1] {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        heap.take_cycle_entry(object, 0, 2, consumed);
        let remaining = 1 - consumed;
        assert_eq!(
            draw(&mut heap, object, &program),
            (remaining, 1 + remaining)
        );
    }
}

#[test]
fn ordering_alone_projects_the_selected_element_before_the_rest() {
    let program = program(
        false,
        vec![Expr::SolveBefore {
            before: vec![Expr::ElementAt {
                array: 0,
                index: 0,
                width: 1,
            }],
            after: vec![Expr::Field(0)],
        }],
    );
    let mut heap = Heap::new();
    let object = heap.new_object(1, 16);
    let queue = heap.random_sequence(0, program.arrays[0].layout, vec![0; 2]);
    heap.store(object, 8, crate::HANDLE_BYTES, queue.into());
    let mut stream = heap.clone();
    for _ in 0..16 {
        let first = stream.random_object(object) & 1;
        stream.random_object(object); // Joint rank of the gate and second element.
        assert_eq!(draw(&mut heap, object, &program).1, 2);
        let queue = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
        assert_eq!(heap.sequence_element(queue, 0), Some(first));
    }
    assert_eq!(heap.random_object(object), stream.random_object(object));
}

#[test]
fn ordering_alone_keeps_the_existing_queue_size() {
    let program = program(
        false,
        vec![Expr::SolveBefore {
            before: vec![Expr::Size(0)],
            after: vec![Expr::Field(0)],
        }],
    );
    for length in 0..=3 {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let queue = heap.random_sequence(0, program.arrays[0].layout, vec![0; length]);
        heap.store(object, 8, crate::HANDLE_BYTES, queue.into());
        assert_eq!(draw(&mut heap, object, &program).1, length as u64);
    }
}
