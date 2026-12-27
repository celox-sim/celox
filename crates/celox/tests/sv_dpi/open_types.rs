//! DPI open dimensions relax only the corresponding bounds (IEEE 1800-2023 7.7, 35.5.6.1).
use super::*;

#[test]
fn incompatible_open_array_actuals_are_rejected_before_lowering() {
    for (formal, declaration) in [
        ("inout int a[]", "byte actual[]"),
        ("input int a[]", "shortreal actual[]"),
        ("input string a[]", "int actual[$]"),
        ("input chandle a[]", "longint actual[2]"),
        ("input chandle a[]", "chandle actual"),
        ("input chandle a[]", "chandle actual[2][2]"),
        ("input longint a[]", "chandle actual[2]"),
        ("input int a[]", "int actual[string]"),
        ("input int a[]", "int actual[][]"),
        ("output int a[]", "int actual[]"),
        ("output int a[]", "int actual[$]"),
        ("input bit [] a[]", "string actual[]"),
        ("input bit [] a[]", "Object actual[]"),
        ("input int a[]", "Object actual"),
        ("input int a[]", "logic [31:0] actual[2]"),
    ] {
        let source = format!(
            r#"
                module Top(input bit clk);
                    class Object; endclass
                    import "DPI-C" function void consume({formal});
                    {declaration};
                    always_ff @(posedge clk) consume(actual);
                endmodule
            "#
        );
        let Err(error) = Simulator::from_sv_sources(vec![(&source, Path::new("dpi.sv"))], "Top")
            .allow_unlinked_dpi_for_elaboration()
            .build_interpreter()
        else {
            panic!("accepted {declaration} as {formal}");
        };
        assert!(
            error.to_string().contains("DPI-C open array"),
            "{declaration} as {formal} failed with {error}"
        );
    }
}
