//! Mailboxes (IEEE 1800-2023 15.4) in forms the shared `mailboxes::*` cases
//! do not cover.
use super::*;

fn simulation(source: &str) -> celox::SimulatorBuilder<'_, celox::Simulation> {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("mailboxes.sv"))], "Top")
}

sv_backends! {
    fn mailbox_predicate_survives_checkpoint(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int first, second);
    mailbox a = new, b = new;
    initial begin
        wait (a.num() || b.num());
        b.get(first);
        wait (a.try_get(second) > 0);
    end
    initial begin
        #3 b.put(int'(17));
        #2 a.put(int'(25));
    end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(1).unwrap();
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            sim.restore(&saved).unwrap();
            sim.run_until(4).unwrap();
            assert_eq!(sim.get(sim.signal("first")), BigUint::from(17u8));
            assert_eq!(sim.get(sim.signal("second")), BigUint::from(0u8));
            sim.run_until(6).unwrap();
            assert_eq!(sim.get(sim.signal("second")), BigUint::from(25u8));
        }
    }

    /// A FIFO parameterized in another package copies both class handles (15.4.9).
    fn generic_mailboxes_copy_structures_and_share_member_handles(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
package common;
class Fifo #(type T = int);
    local mailbox #(T) messages;
    function new();
        messages = new(1);
    endfunction
    task put(T item); messages.put(item); endtask
    task get(output T item); messages.get(item); endtask
    task peek(output T item); messages.peek(item); endtask
    function int try_get(output T item); return messages.try_get(item); endfunction
    function int try_put(T item); return messages.try_put(item); endfunction
    function int try_peek(output T item); return messages.try_peek(item); endfunction
endclass
endpackage
package types;
import common::*;
class Item;
    int value;
endclass
typedef struct { Item item; Fifo #(Item) queue; } Message;
endpackage
module Top(output int ok);
import types::*; import common::*;
    Message sent, received;
    Fifo #(Message) fifo;
    Item original, retrieved;
    initial begin
        fifo = new;
        sent.item = new;
        sent.queue = new;
        original = sent.item;
        original.value = 1;
        fifo.put(sent);
        ok = !fifo.try_put(sent);
        sent.item = null;
        original.value = 2;
        fifo.peek(received);
        ok &= received.item == original && received.queue == sent.queue && received.item.value == 2;
        received.item = null;
        ok &= fifo.try_peek(received) && received.item == original;
        received.item = null;
        fifo.get(received);
        ok &= received.item == original;
        received.queue.put(original);
        sent.queue.get(retrieved);
        ok &= retrieved == original;
        ok &= fifo.try_put(received);
        ok &= fifo.try_get(received);
        ok &= received.item == original;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    /// Only successful reads copy out. A failed try_get or try_peek preserves all members.
    fn structure_mailboxes_copy_wide_four_state_and_string_members(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
class Item;
    int value;
endclass
typedef struct { Item item; string name; logic[74:0] flags; } Message;
module Top(output int ok);
    Message sent, received;
    mailbox #(Message) m;
    Item original;
    initial begin
        m = new;
        sent.item = new;
        original = sent.item;
        sent.name = "a";
        sent.flags = {4'bx1z0, 71'h555};
        m.put(sent);
        sent.item = null;
        sent.name = "b";
        m.peek(received);
        ok = received.item == original && received.name == "a" && received.flags === sent.flags;
        received.item = null;
        ok &= m.try_get(received) && received.item == original;
        ok &= !m.try_get(received) && received.item == original;
        ok &= !m.try_peek(received) && received.name == "a";
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    /// A blocking get captures the receiver of a structure property before
    /// waiting. All members are copied out together on successful reads.
    fn structure_mailboxes_write_captured_class_properties(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
class Item;
    int value;
endclass
typedef struct { Item item; string name; logic [74:0] flags; } Message;
typedef struct { bit [2:0] tag; bit [5:0] data; } Header;
class Holder;
    Message message;
    Header header;
endclass
module Top(output int ok);
    mailbox #(Message) m = new;
    mailbox #(Header) headers = new;
    Message sent;
    Header header;
    Holder holder, original;
    initial begin
        holder = new;
        original = holder;
        sent.item = new;
        sent.name = "sent";
        sent.flags = {4'bx1z0, 71'h555};
        fork
            m.get(holder.message);
            begin
                #1 holder = new;
                holder.message.name = "replacement";
                m.put(sent);
            end
        join
        ok = original.message.item == sent.item && original.message.name == "sent"
            && original.message.flags === sent.flags && holder.message.name == "replacement";
        m.put(sent);
        m.peek(holder.message);
        ok &= holder.message.name == "sent" && holder.message.flags === sent.flags;
        holder.message.item = null;
        ok &= m.try_peek(holder.message) && holder.message.item == sent.item;
        holder.message.name = "changed";
        ok &= m.try_get(holder.message) && holder.message.name == "sent";
        holder.message.name = "preserved";
        ok &= !m.try_get(holder.message) && !m.try_peek(holder.message);
        ok &= holder.message.item == sent.item && holder.message.name == "preserved"
            && holder.message.flags === sent.flags;
        header.tag = 5;
        header.data = 37;
        headers.put(header);
        ok &= headers.try_get(holder.header);
        ok &= holder.header.tag == 5 && holder.header.data == 37;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    /// A structure in a queue or a dynamic array is a record. Capture its
    /// index before waiting and replace just that record on success.
    fn structure_mailboxes_write_captured_container_elements(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
typedef struct { string name; } Message;
module Top(output int ok);
    mailbox #(Message) m = new;
    Message sent, q[$], a[];
    int i;
    task automatic send(const ref Message value);
        m.put(value);
    endtask
    initial begin
        q.push_back('{"first"});
        q.push_back('{"second"});
        a = new[2];
        i = 0;
        sent.name = "sent";
        fork
            m.get(q[i]);
            begin
                #1 i = 1;
                q[1] = '{"changed"};
                send(sent);
            end
        join
        ok = q[0].name == "sent" && q[1].name == "changed";
        m.put(sent);
        m.peek(a[1]);
        ok &= a[1].name == "sent";
        a[1] = '{"preserved"};
        ok &= m.try_peek(q[1]) && q[1].name == "sent";
        ok &= m.try_get(a[0]) && a[0].name == "sent";
        ok &= !m.try_get(a[1]) && !m.try_peek(q[1]);
        ok &= a[1].name == "preserved" && q[1].name == "sent";
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    /// 15.4.5, 15.4.7: a message unblocks every waiting peek and the first
    /// waiting get; waiting gets take messages in arrival order. Four-state
    /// messages keep their unknown bits.
    fn mailboxes_wake_peeks_and_gets_in_arrival_order(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int order, output logic [7:0] seen, output logic [7:0] last);
    mailbox #(logic [7:0]) m = new;
    initial begin
        fork
            begin logic [7:0] v; m.peek(v); seen = v; order = order * 10 + 1; end
            begin logic [7:0] v; m.peek(v); order = order * 10 + 2; end
            begin logic [7:0] v; #1 m.get(v); order = order * 10 + 3; end
            begin logic [7:0] v; #2 m.get(v); last = v; order = order * 10 + 4; end
            begin #3 m.put(8'b1x0z_0101); #1 m.put(8'h0f); end
        join
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        let order = sim.signal("order");
        let seen = sim.signal("seen");
        let last = sim.signal("last");
        assert_eq!(sim.get(order), BigUint::from(123u32));
        assert_eq!(
            sim.get_four_state(seen),
            (BigUint::from(0b1100_0101u8), BigUint::from(0b0101_0000u8))
        );
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(order), BigUint::from(1234u32));
        assert_eq!(sim.get(last), BigUint::from(0x0fu8));
    }

    /// A message keeps its object alive while only the mailbox holds it,
    /// across heap collections, as `uvm_tlm_fifo` holds transactions.
    fn mailboxes_keep_their_messages_alive(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int id, output int made);
    class Item;
        int id;
        int payload[$];
        function new(int i); id = i; endfunction
    endclass
    mailbox #(Item) m = new;
    initial begin
        Item item;
        item = new(42);
        m.put(item);
        item = null;
        repeat (200) begin
            repeat (100) begin
                Item garbage;
                garbage = new(made);
                garbage.payload.push_back(made);
                made++;
            end
            #1;
        end
        m.get(item);
        id = item.id;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(201).unwrap();
        let id = sim.signal("id");
        let made = sim.signal("made");
        assert_eq!(sim.get(made), BigUint::from(20_000u32));
        assert_eq!(sim.get(id), BigUint::from(42u8));
    }

    /// Hold a class handle and a string in the queue and a separate
    /// string in a blocked put during heap collections (15.4.3, 15.4.9).
    fn untyped_mailbox_traces_queued_and_blocked_payloads(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int id, output bit same);
    class Item;
        int id;
        int payload[$];
        function new(int i); id = i; endfunction
    endclass
    mailbox m = new(2);
    initial begin
        Item item;
        string msg;
        item = new(42);
        m.put(item);
        item = null;
        msg = $sformatf("id %0d", 42);
        m.put(msg);
        msg = $sformatf("next %0d", 43);
        m.put(msg);
    end
    initial begin
        Item got;
        string text;
        repeat (200) begin
            repeat (100) begin
                Item garbage;
                garbage = new(3);
                garbage.payload.push_back(4);
            end
            #1;
        end
        m.get(got);
        id = got.id;
        m.get(text);
        same = text == "id 42";
        m.get(text);
        same = same && text == "next 43";
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(201).unwrap();
        assert_eq!(sim.get(sim.signal("id")), BigUint::from(42u8));
        assert_eq!(sim.get(sim.signal("same")), BigUint::from(1u8));
    }

    /// A mailbox lives while a handle reaches it, across heap collections
    /// and many mailboxes that become garbage.
    fn mailboxes_survive_heap_collections(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int made, output int got);
    class Holder;
        mailbox #(int) box;
        function new(); box = new(1); endfunction
    endclass
    Holder holder;
    initial begin
        holder = new;
        holder.box.put(7);
        repeat (100) begin
            repeat (50) begin
                mailbox #(int) garbage;
                garbage = new;
                garbage.put(made);
                made++;
            end
            #1;
        end
        holder.box.get(got);
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(101).unwrap();
        let made = sim.signal("made");
        let got = sim.signal("got");
        assert_eq!(sim.get(made), BigUint::from(5000u32));
        assert_eq!(sim.get(got), BigUint::from(7u8));
    }

    /// `num` and the `try_*` methods return `int`, which compares as signed.
    fn mailbox_results_are_signed(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [3:0] ok);
    mailbox #(int) box = new(1);
    int m;
    initial begin
        ok[0] = box.num() > -1;
        ok[1] = box.try_put(1) > -1;
        ok[2] = box.try_peek(m) > -1;
        ok[3] = box.try_get(m) > -1;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        let ok = sim.signal("ok");
        assert_eq!(sim.get(ok), BigUint::from(0b1111u8));
    }

    /// Waiting processes are served in arrival order whatever order they run
    /// in: consecutive puts go to the gets in the order they began to wait,
    /// a peek queued before a get sees the message that the get takes while a
    /// peek queued after the get waits for the next message, and room goes to
    /// the puts in the order they began to wait (15.4.3, 15.4.5, 15.4.7).
    fn mailboxes_serve_waiting_processes_in_arrival_order(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int late, output int early, output int peeked, output int got,
           output int after_get, output int order);
    mailbox #(int) m = new, n = new, b = new(1);
    initial begin
        fork
            begin #1 m.get(late); end
            begin m.get(early); end
            begin #2 m.put(1); m.put(2); end
        join
        fork
            begin n.peek(peeked); end
            begin #1 n.get(got); end
            begin #2 n.peek(after_get); end
            begin #3 n.put(5); #1 n.put(6); end
        join
        b.put(0);
        fork
            begin #1 b.put(2); end
            begin b.put(1); end
            begin
                int v;
                #2 repeat (3) begin b.get(v); order = order * 10 + v; end
            end
        join
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(8).unwrap();
        assert_eq!(sim.get(sim.signal("early")), BigUint::from(1u8));
        assert_eq!(sim.get(sim.signal("late")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("peeked")), BigUint::from(5u8));
        assert_eq!(sim.get(sim.signal("got")), BigUint::from(5u8));
        assert_eq!(sim.get(sim.signal("after_get")), BigUint::from(6u8));
        assert_eq!(sim.get(sim.signal("order")), BigUint::from(12u8));
    }

    /// A process that ends after a message was handed to it takes the
    /// message along, as one that ends after a semaphore gave it keys keeps
    /// them; one that ends while its message waits for room never puts it.
    /// Both leave the mailbox working.
    fn mailboxes_forget_ended_waiters(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int x, output int y, output int z, output bit [1:0] ok);
    mailbox #(int) m = new, b = new(1);
    process p, q;
    initial begin
        fork begin p = process::self(); m.get(x); end join_none
        #1 m.put(1);
        p.kill();
        m.put(2);
        ok[0] = m.num() == 1;
        m.get(y);
        b.put(3);
        fork begin q = process::self(); b.put(9); end join_none
        #1 q.kill();
        b.get(z);
        ok[1] = b.num() == 0;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("x")), BigUint::from(0u8));
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("z")), BigUint::from(3u8));
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(0b11u8));
    }

    fn mailbox_structure_property_captures_one_receiver(sim) {
        @setup {
            let source = r#"typedef struct { byte hi, lo; } Pair;
                class Holder;
                    Pair pair;
                endclass
                module Top(output int calls, output bit [15:0] word);
                    Holder h;
                    Pair sent;
                    mailbox #(Pair) m = new;
                    function automatic Holder owner();
                        calls++;
                        return h;
                    endfunction
                    initial begin
                        h = new;
                        sent.hi = 8'h12;
                        sent.lo = 8'h34;
                        m.put(sent);
                        m.get(owner().pair);
                        word = {h.pair.hi, h.pair.lo};
                    end
                endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("calls")), BigUint::from(1u8));
        assert_eq!(sim.get(sim.signal("word")), BigUint::from(0x1234u16));
    }

    fn mailbox_property_concat_sign_extends_before_splitting(sim) {
        @setup {
            let source = r#"module Top(output bit [7:0] hi, lo);
                class Holder;
                    byte hi, lo;
                endclass
                mailbox #(byte) m = new;
                Holder h;
                initial begin
                    h = new;
                    m.put(-1);
                    m.get({h.hi, h.lo});
                    hi = h.hi;
                    lo = h.lo;
                end
            endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("hi")), BigUint::from(255u8));
        assert_eq!(sim.get(sim.signal("lo")), BigUint::from(255u8));
    }

    fn mailbox_property_concat_captures_each_receiver(sim) {
        @setup {
            let source = r#"module Top(output int calls, output bit [15:0] word);
                class Holder;
                    byte hi, lo;
                endclass
                mailbox #(shortint) m = new;
                Holder first, second;
                function automatic Holder owner();
                    calls++;
                    if (calls == 1) return first;
                    return second;
                endfunction
                initial begin
                    first = new;
                    second = new;
                    m.put(16'h1234);
                    m.get({owner().hi, owner().lo});
                    word = {first.hi, second.lo};
                end
            endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("calls")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("word")), BigUint::from(0x1234u16));
    }

    fn mailbox_concat_uses_the_signed_message_width(sim) {
        @setup {
            let source = r#"module Top(output bit [7:0] hi, lo);
                mailbox #(byte) m = new;
                initial begin
                    m.put(-1);
                    m.get({hi, lo});
                end
            endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        for name in ["hi", "lo"] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(255u8), "{name}");
        }
    }

    fn mailbox_concat_freezes_the_forced_vector_selector(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module Top(output bit [1:0] v, output bit other);
                    mailbox #(bit [1:0]) m = new;
                    int i;
                    initial begin
                        force v[1] = 1;
                        i = 0;
                        other = 1;
                        fork
                            m.get({v[i],other});
                            begin
                                #1 i = 1;
                                m.put(0);
                            end
                        join
                    end
                endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("v")),BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("other")),BigUint::from(0u8));
    }

    fn mailbox_output_uses_the_captured_bit_and_current_force(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
                module Top(output bit [1:0] v, before_release);
                    mailbox #(bit) m = new;
                    int i;
                    initial begin
                        force v[1] = 1;
                        i = 0;
                        fork
                            m.get(v[i]);
                            begin
                                #1 i = 1;
                                m.put(0);
                            end
                        join
                        before_release = v;
                        fork
                            m.get(v[i]);
                            begin
                                #1 release v[1];
                                i = 0;
                                m.put(0);
                            end
                        join
                    end
                endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("before_release")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("v")), BigUint::from(0u8));
    }

    fn mailbox_concat_captures_nested_member_selects_before_waiting(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit [3:0] result);
                typedef struct packed {bit [2:0] a; bit b;} pair_t;
                pair_t s;
                mailbox #(bit [1:0]) m = new;
                int i;
                initial begin
                    m.get({s.a[i], s.b});
                    result = s;
                end
                initial begin
                    #1; i=2; m.put(3);
                end
            endmodule"#;
        }
        @build simulation(source);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(3u8));
    }

    fn mailbox_concat_checks_the_tag_again_after_waiting(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit other);
                typedef union tagged packed {void Empty; bit [7:0] Full;} item_t;
                item_t item;
                mailbox #(bit [8:0]) m = new;
                initial begin
                    item = tagged Full 0;
                    m.get({item.Full, other});
                end
                initial begin
                    #1; item = tagged Empty; m.put(3);
                end
            endmodule"#;
        }
        @build simulation(source);
        let error = sim.run_until(2).unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
        assert_eq!(sim.get(sim.signal("other")), BigUint::from(0u8));
    }

    fn mailbox_concat_rechecks_the_tag_of_the_original_element(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit other);
                typedef union tagged packed {void Empty; bit [7:0] Full;} item_t;
                item_t items[2];
                int i;
                mailbox #(bit [8:0]) m = new;
                initial begin
                    items = '{tagged Full 0, tagged Full 0};
                    m.get({items[i].Full, other});
                end
                initial begin
                    #1; i = 1; items[0] = tagged Empty; m.put(3);
                end
            endmodule"#;
        }
        @build simulation(source);
        let error = sim.run_until(2).unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
        assert_eq!(sim.get(sim.signal("other")), BigUint::from(0u8));
    }

    fn mailbox_peek_checks_and_writes_the_original_element_once(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output int calls, output bit [7:0] result);
                typedef union tagged packed {void Empty; bit [7:0] Full;} item_t;
                item_t items[2];
                int i;
                mailbox #(byte) m = new;
                function automatic int pick();
                    calls++;
                    return i;
                endfunction
                initial begin
                    items = '{tagged Full 0, tagged Full 0};
                    m.peek(items[pick()].Full);
                    result = items[0].Full;
                end
                initial begin
                    #1; i = 1; items[1] = tagged Empty; m.put(42);
                end
            endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("calls")), BigUint::from(1u8));
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u8));
    }

    fn mailbox_concat_distinguishes_two_calls_to_the_same_selector(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output int calls, output bit [15:0] result);
                typedef union tagged packed {void Empty; bit [7:0] Full;} item_t;
                item_t items[2];
                mailbox #(bit [15:0]) m = new;
                function automatic int pick();
                    calls++;
                    return calls - 1;
                endfunction
                initial begin
                    items = '{tagged Full 0, tagged Full 0};
                    m.get({items[pick()].Full, items[pick()].Full});
                    result = {items[0].Full, items[1].Full};
                end
                initial begin
                    #1; m.put(16'h1234);
                end
            endmodule"#;
        }
        @build simulation(source);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("calls")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(0x1234u16));
    }

    /// A message is assigned to a wider variable as a value of its own
    /// signedness.
    fn mailbox_messages_keep_their_signedness(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int got, output int peeked, output int tried,
           output longint unsigned wide);
    mailbox #(byte) m = new;
    mailbox #(byte unsigned) u = new;
    initial begin
        m.put(-1);
        m.peek(peeked);
        void'(m.try_get(tried));
        m.put(-2);
        m.get(got);
        u.put(8'hff);
        u.get(wide);
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("peeked")), BigUint::from(u32::MAX));
        assert_eq!(sim.get(sim.signal("tried")), BigUint::from(u32::MAX));
        assert_eq!(sim.get(sim.signal("got")), BigUint::from(u32::MAX - 1));
        assert_eq!(sim.get(sim.signal("wide")), BigUint::from(0xffu8));
    }

    /// A process that a mailbox serves while it is suspended collects the
    /// result when it is resumed.
    fn mailboxes_serve_suspended_processes(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int x, output bit [1:0] done);
    mailbox #(int) m = new, b = new(1);
    process p, q;
    initial begin
        int v;
        fork begin p = process::self(); m.get(x); done[0] = 1; end join_none
        b.put(1);
        fork begin q = process::self(); b.put(2); done[1] = 1; end join_none
        #1 p.suspend();
        q.suspend();
        #1 m.put(5);
        b.get(v);
        #1 p.resume();
        q.resume();
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("done")), BigUint::from(0u8));
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("x")), BigUint::from(5u8));
        assert_eq!(sim.get(sim.signal("done")), BigUint::from(0b11u8));
    }

    /// A message narrower than the message type is extended as its own
    /// signedness says.
    fn mailbox_puts_extend_messages_by_their_signedness(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int a, output int unsigned b, output int c);
    mailbox #(int) m = new;
    mailbox #(int unsigned) u = new;
    byte unsigned v = 8'hff;
    byte s = -1;
    initial begin
        m.put(v);
        m.get(a);
        u.put(s);
        u.get(b);
        void'(m.try_put(v));
        m.get(c);
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("a")), BigUint::from(0xffu8));
        assert_eq!(sim.get(sim.signal("b")), BigUint::from(u32::MAX));
        assert_eq!(sim.get(sim.signal("c")), BigUint::from(0xffu8));
    }

    /// A mailbox type names a mailbox type as its message type directly.
    fn mailboxes_of_mailboxes(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int v, output int w);
    mailbox #(mailbox #(int)) boxes = new;
    std::mailbox #(std::mailbox #(int)) scoped = new;
    initial begin
        mailbox #(int) inner = new, got;
        boxes.put(inner);
        boxes.get(got);
        got.put(4);
        inner.get(v);
        scoped.put(inner);
        scoped.get(got);
        got.put(6);
        inner.get(w);
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("v")), BigUint::from(4u8));
        assert_eq!(sim.get(sim.signal("w")), BigUint::from(6u8));
    }

    /// Mailboxes of process and event handles, whose messages a variable of
    /// the same type receives.
    fn mailboxes_of_processes_and_events(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [1:0] ok);
    mailbox #(event) events = new;
    mailbox #(process) processes = new;
    event e;
    initial begin
        event got;
        process p;
        events.put(e);
        events.get(got);
        fork begin #1 ->e; end join_none
        @got ok[0] = 1;
        processes.put(process::self());
        void'(processes.try_get(p));
        ok[1] = p.status() == process::RUNNING;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(0b11u8));
    }

    /// The methods that return a message write it to a class property, also
    /// one a method of its class names.
    fn mailboxes_write_class_properties(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int id, output int count, output bit ok);
    class item;
        int id;
        string name;
        int count;
        task take(mailbox #(int) m);
            m.get(count);
        endtask
    endclass
    mailbox #(int) ids = new;
    mailbox #(string) names = new;
    initial begin
        item t = new;
        ids.put(7);
        names.put("seven");
        ids.get(t.id);
        void'(names.try_peek(t.name));
        fork t.take(ids); join_none
        #1 ids.put(3);
        #1 id = t.id;
        count = t.count;
        ok = t.name == "seven";
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("id")), BigUint::from(7u8));
        assert_eq!(sim.get(sim.signal("count")), BigUint::from(3u8));
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }
}

#[test]
fn structure_mailboxes_reject_const_ref_destinations() {
    for read in [
        "m.get(r)",
        "m.peek(r)",
        "n = m.try_get(r)",
        "n = m.try_peek(r)",
    ] {
        let source = format!(
            "module Top;
                typedef struct {{ string name; }} Message;
                mailbox #(Message) m = new;
                Message output_value;
                task automatic receive(const ref Message r);
                    int n;
                    {read};
                endtask
                initial receive(output_value);
            endmodule"
        );
        let Some(error) = simulation(&source).build().err() else {
            panic!("const ref accepted by {read}");
        };
        assert!(
            format!("{error:?}").contains("const ref argument cannot be written"),
            "{read}: {error}"
        );
    }
}

#[test]
fn mailbox_receives_require_a_writable_virtual_member() {
    for (binding, target, message) in [
        ("virtual Bus.reader v = bus;", "v.value", "an input of"),
        ("virtual Bus v = bus;", "v.line", "net `line`"),
        ("virtual Bus.reader v = bus;", "v.words[1]", "an input of"),
        ("virtual Bus v = bus;", "v.lines[0]", "net `lines`"),
        (
            "virtual Bus v = bus;",
            "v.words[0][1]",
            "unpacked array element",
        ),
        (
            "virtual Bus.monitor v = bus;",
            "v.cb.value",
            "other than by a synchronous drive",
        ),
    ] {
        for call in [
            format!("m.get({target});"),
            format!("rc = m.try_peek({target});"),
        ] {
            let source = format!(
                "interface Bus(input bit clk);
                    int value;
                    wire line;
                    int words[2];
                    wire lines[2];
                    clocking cb @(posedge clk); input value; endclocking
                    modport monitor(clocking cb);
                    modport reader(input value, words);
                endinterface
                module Top;
                    bit clk;
                    Bus bus(clk);
                    {binding}
                    mailbox m = new;
                    int rc;
                    initial {call}
                endmodule"
            );
            let Err(error) = simulation(&source).build_interpreter() else {
                panic!("accepted {call}");
            };
            let error = error.to_string().replace('│', " ");
            let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(error.contains(message), "{call}: {error}");
        }
    }
}

#[test]
fn mailbox_receives_check_null_before_blocking() {
    for call in ["m.get(v.data);", "rc = m.try_peek(v.data);"] {
        let source = format!(
            "`timescale 1ns/1ns
            interface Bus; int data; endinterface
            module Top;
                Bus bus();
                virtual Bus v;
                mailbox m = new;
                int rc;
                initial #1 {call}
            endmodule"
        );
        let mut sim = simulation(&source).build().unwrap();
        let error = sim.run_until(2).expect_err(call).to_string();
        assert!(
            error.contains("null virtual interface accessed"),
            "{call}: {error}"
        );
    }
}

/// A blocking operation must report a mismatched type whether the box
/// already held the message or a writer supplied it later (15.4.5, 15.4.7).
#[test]
fn untyped_mailbox_reports_blocking_type_mismatches() {
    for method in ["get", "peek"] {
        for (send, receive) in [("1", "2"), ("2", "1")] {
            let source = format!(
                "`timescale 1ns/1ns
                module Top;
                    mailbox m = new;
                    int i;
                    string s;
                    initial #{send} m.put(i);
                    initial #{receive} m.{method}(s);
                endmodule"
            );
            let mut sim = simulation(&source).build().unwrap();
            let error = sim.run_until(3).unwrap_err().to_string();
            assert!(
                error.contains("mailbox message type mismatch")
                    && error.contains("bit signed [31:0]")
                    && error.contains("string"),
                "{method} {send}: {error}"
            );
        }
    }
}

/// A negative bound is an error (15.4.1).
#[test]
fn negative_mailbox_bounds_are_errors() {
    for bound in ["-1", "n"] {
        let source = format!(
            "`timescale 1ns/1ns\nmodule Top; mailbox #(int) m; byte n = -1; initial begin #1 m = new({bound}); end endmodule"
        );
        let mut sim = simulation(&source).build().unwrap();
        let error = format!("{:?}", sim.run_until(2).unwrap_err());
        assert!(error.contains("negative bound"), "{bound}: {error}");
    }
}

/// Mailbox forms that Celox does not implement, or that IEEE 1800-2023 15.4
/// does not allow, are rejected.
#[test]
fn unsupported_mailbox_forms_are_rejected() {
    for (body, construct) in [
        (
            "typedef struct { int a; } Packet; typedef struct { int a; } Other;
             mailbox #(Packet) m = new; Other r; initial m.get(r);",
            "mailbox get with a different structure type",
        ),
        (
            "mailbox #(int) m = new; function void f(); int v; m.get(v); endfunction",
            "mailbox put, get or peek",
        ),
        (
            "mailbox #(int) m = new; int x; initial x = m.put(1);",
            "mailbox put, which is a task, used as a value",
        ),
        (
            "mailbox #(real) m = new; longint v; initial m.get(v);",
            "is not equivalent to `real`",
        ),
        (
            "mailbox #(shortreal) m = new; real v; initial m.try_put(v);",
            "is not equivalent to `shortreal`",
        ),
        (
            "mailbox #(chandle) m = new; longint v; initial m.put(v);",
            "is not equivalent to `chandle`",
        ),
        (
            "mailbox #(int) m = new; string s; initial m.get(s);",
            "mailbox get into a variable of another type than its messages",
        ),
        (
            "mailbox #(event) m = new; process p; initial m.get(p);",
            "mailbox get into a variable of another type than its messages",
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = simulation(&source)
            .build()
            .err()
            .unwrap_or_else(|| panic!("{body} must be rejected"));
        let error = format!("{error:?}");
        assert!(error.contains(construct), "{body}: {error}");
    }
}
