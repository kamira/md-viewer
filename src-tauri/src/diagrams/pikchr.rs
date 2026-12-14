//! Pikchr, drawn in-process by the bundled C library.

use ::pikchr::{Pikchr, PikchrFlags};

use super::DiagramError;

pub fn render(source: &str) -> Result<String, DiagramError> {
    // The default flags report errors as plain text.
    Pikchr::render(source, None, PikchrFlags::default())
        .map(|svg| svg.rendered().to_string())
        .map_err(|message| DiagramError::Failed { message })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pikchr_renders_svg() {
        let svg = render(r#"box "A"; arrow; box "B""#).unwrap();
        assert!(svg.contains("<svg"), "{svg}");
    }

    #[test]
    fn pikchr_error_is_failed() {
        let result = render("box box box (((");
        assert!(
            matches!(result, Err(DiagramError::Failed { .. })),
            "{result:?}"
        );
    }
}
