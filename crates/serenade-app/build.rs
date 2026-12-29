use std::{collections::BTreeSet, env, error::Error, fmt::Write, fs, path::Path};

use fluent_syntax::{
    ast::{CallArguments, Entry, Expression, InlineExpression, Pattern, PatternElement},
    parser,
};
use winresource::WindowsResource;

const ICON: &str = "../../assets/icon/serenade.ico";
const ENGLISH: &str = "../../assets/locales/en/main.ftl";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ENGLISH}");
    let english = fs::read_to_string(ENGLISH)?;
    let texts = parser::parse(english.as_str())
        .map_err(|(_, errors)| format!("{ENGLISH} has mistakes: {errors:?}"))?;
    let mut code = String::new();
    for entry in &texts.body {
        if let Entry::Message(message) = entry
            && let Some(pattern) = &message.value
        {
            let mut variables = BTreeSet::new();
            in_pattern(pattern, &mut variables);
            write_function(&mut code, message.id.name, &variables)?;
        }
    }
    let folder = env::var("OUT_DIR")?;
    fs::write(Path::new(&folder).join("texts.rs"), code)?;
    describe_program()?;
    Ok(())
}

fn describe_program() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ICON}");
    WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "Serenade")
        .set("FileDescription", "Serenade")
        .compile_for("serenade")?;
    Ok(())
}

fn write_function(code: &mut String, id: &str, variables: &BTreeSet<&str>) -> std::fmt::Result {
    let name = id.replace('-', "_");
    write!(code, "pub fn {name}(")?;
    for variable in variables {
        write!(code, "{variable}: impl Into<FluentValue<'static>>, ")?;
    }
    write!(code, ") -> SharedString {{ say(\"{id}\", [")?;
    for variable in variables {
        write!(code, "(\"{variable}\", {variable}.into()), ")?;
    }
    writeln!(code, "]) }}")
}

fn in_pattern<'a>(pattern: &Pattern<&'a str>, variables: &mut BTreeSet<&'a str>) {
    for element in &pattern.elements {
        if let PatternElement::Placeable { expression } = element {
            in_expression(expression, variables);
        }
    }
}

fn in_expression<'a>(expression: &Expression<&'a str>, variables: &mut BTreeSet<&'a str>) {
    match expression {
        Expression::Inline(inline) => in_inline(inline, variables),
        Expression::Select { selector, variants } => {
            in_inline(selector, variables);
            for variant in variants {
                in_pattern(&variant.value, variables);
            }
        }
    }
}

fn in_inline<'a>(inline: &InlineExpression<&'a str>, variables: &mut BTreeSet<&'a str>) {
    match inline {
        InlineExpression::VariableReference { id } => {
            variables.insert(id.name);
        }
        InlineExpression::FunctionReference {
            arguments: CallArguments { positional, .. },
            ..
        } => {
            for argument in positional {
                in_inline(argument, variables);
            }
        }
        InlineExpression::Placeable { expression } => in_expression(expression, variables),
        _ => {}
    }
}
