//! Every calcite-math function against java.lang.Math on the pinned JDK (vanilla.toml jdk_release), bit for bit.

use calcite_parity::run_java;

const SAMPLES: &str = "1000000";
const SHOWN_MISMATCHES: usize = 12;

enum Function {
    Unary(fn(f64) -> f64),
    Binary(fn(f64, f64) -> f64),
}

fn bits(text: &str) -> f64 {
    f64::from_bits(text.parse::<i64>().unwrap_or_else(|error| panic!("{text:?} is not bits: {error}")) as u64)
}

fn matches_vanilla(name: &str, function: Function) {
    let vanilla = run_java(env!("CARGO_MANIFEST_DIR"), "tests/MathParity.java", &[SAMPLES, name], &[]);
    let mut mismatches = Vec::new();
    for line in &vanilla {
        let (label, expected) = line.split_once('=').expect("a line has a result");
        let inputs: Vec<f64> = label.split(' ').skip(1).map(bits).collect();
        let ours = match (&function, inputs.as_slice()) {
            (Function::Unary(function), [x]) => function(*x),
            (Function::Binary(function), [a, b]) => function(*a, *b),
            _ => panic!("{line:?} has the wrong number of inputs for {name}"),
        };
        let ours = ours.to_bits() as i64;
        if ours.to_string() != expected {
            mismatches.push(format!("{label}: vanilla {expected} ({:e}), ours {ours} ({:e})", bits(expected), f64::from_bits(ours as u64)));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{name}: {} of {} results differ from Math.{name}\n{}",
        mismatches.len(),
        vanilla.len(),
        mismatches.iter().take(SHOWN_MISMATCHES).cloned().collect::<Vec<_>>().join("\n")
    );
}

macro_rules! unary {
    ($($test:ident: $name:literal => $function:path),* $(,)?) => {
        $(
            #[test]
            fn $test() {
                matches_vanilla($name, Function::Unary($function));
            }
        )*
    };
}

macro_rules! binary {
    ($($test:ident: $name:literal => $function:path),* $(,)?) => {
        $(
            #[test]
            fn $test() {
                matches_vanilla($name, Function::Binary($function));
            }
        )*
    };
}

unary! {
    sin_matches_vanilla: "sin" => calcite_math::sin,
    cos_matches_vanilla: "cos" => calcite_math::cos,
    tan_matches_vanilla: "tan" => calcite_math::tan,
    asin_matches_vanilla: "asin" => calcite_math::asin,
    acos_matches_vanilla: "acos" => calcite_math::acos,
    atan_matches_vanilla: "atan" => calcite_math::atan,
    exp_matches_vanilla: "exp" => calcite_math::exp,
    log_matches_vanilla: "log" => calcite_math::log,
    log10_matches_vanilla: "log10" => calcite_math::log10,
    sqrt_matches_vanilla: "sqrt" => calcite_math::sqrt,
    cbrt_matches_vanilla: "cbrt" => calcite_math::cbrt,
    sinh_matches_vanilla: "sinh" => calcite_math::sinh,
    cosh_matches_vanilla: "cosh" => calcite_math::cosh,
    tanh_matches_vanilla: "tanh" => calcite_math::tanh,
    expm1_matches_vanilla: "expm1" => calcite_math::expm1,
    log1p_matches_vanilla: "log1p" => calcite_math::log1p,
}

binary! {
    pow_matches_vanilla: "pow" => calcite_math::pow,
    atan2_matches_vanilla: "atan2" => calcite_math::atan2,
    hypot_matches_vanilla: "hypot" => calcite_math::hypot,
    remainder_matches_vanilla: "fmod" => calcite_math::remainder,
}
