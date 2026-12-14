//! Pikchr, drawn in-process by the bundled C library.

use ::pikchr::{Pikchr, PikchrFlags};

use super::DiagramError;

pub fn render(source: &str) -> Result<String, DiagramError> {
    // The default flags report errors as plain text.
    Pikchr::render(source, None, PikchrFlags::default())
        .map(|svg| sized(svg.rendered()))
        .map_err(|message| DiagramError::Failed { message })
}

/// Pikchr gives its drawing a `viewBox` and no size, which makes it as wide as
/// whatever holds it. The size of the box is the drawing's own.
fn sized(svg: &str) -> String {
    const VIEW: &str = " viewBox=\"";
    let size = svg.find(VIEW).and_then(|at| {
        let (view, _) = svg[at + VIEW.len()..].split_once('"')?;
        let mut parts = view.split_whitespace().skip(2);
        Some((at, parts.next()?, parts.next()?))
    });
    match size {
        // An empty drawing has no `viewBox` and stays as it is.
        Some((at, width, height)) => format!(
            "{} width=\"{width}\" height=\"{height}\"{}",
            &svg[..at],
            &svg[at..]
        ),
        None => svg.to_string(),
    }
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

    // Without them the drawing stretches over the whole width of the page.
    #[test]
    fn pikchr_svg_has_its_natural_size() {
        let svg = render(r#"box "A"; arrow; box "B""#).unwrap();
        let (tag, _) = svg.split_once('>').unwrap();
        let attr = |name: &str| {
            let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
            rest.split_once('"').map(|(value, _)| value.to_string())
        };
        let view = attr("viewBox").unwrap();
        let size: Vec<&str> = view.split(' ').skip(2).collect();
        assert_eq!(attr("width").as_deref(), Some(size[0]), "{tag}");
        assert_eq!(attr("height").as_deref(), Some(size[1]), "{tag}");
        assert_eq!(tag.matches(" width=").count(), 1, "{tag}");
    }
}
