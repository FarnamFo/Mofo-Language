enum FormatSegment {
    Literal(String),
    Placeholder,
}

fn parse_format_segments(template: &str) -> Result<Vec<FormatSegment>, String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut chars = template.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '{' => match chars.peek().copied() {
                Some('{') => {
                    chars.next();
                    current.push('{');
                }
                Some('}') => {
                    chars.next();
                    if !current.is_empty() {
                        segments.push(FormatSegment::Literal(std::mem::take(&mut current)));
                    }
                    segments.push(FormatSegment::Placeholder);
                }
                _ => {
                    return Err(
                        "Invalid or unclosed '{' in formatf() template; use '{}' or '{{'."
                            .to_string(),
                    );
                }
            },
            '}' => {
                if chars.peek().copied() == Some('}') {
                    chars.next();
                    current.push('}');
                } else {
                    return Err(
                        "Single '}' encountered in formatf() template; use '}}'.".to_string(),
                    );
                }
            }
            other => current.push(other),
        }
    }

    if !current.is_empty() {
        segments.push(FormatSegment::Literal(current));
    }
    Ok(segments)
}

/// Validates a `formatf()` template string and returns its `{}` placeholder count.
pub fn count_format_placeholders(template: &str) -> Result<usize, String> {
    let segments = parse_format_segments(template)?;
    Ok(segments
        .iter()
        .filter(|seg| matches!(seg, FormatSegment::Placeholder))
        .count())
}

/// Renders a `formatf()` template using pre-formatted argument strings.
pub fn render_format_template(template: &str, values: &[String]) -> Result<String, String> {
    let segments = parse_format_segments(template)?;
    let expected = segments
        .iter()
        .filter(|seg| matches!(seg, FormatSegment::Placeholder))
        .count();
    if expected != values.len() {
        return Err(format!(
            "formatf() template expects {} argument(s), got {}.",
            expected,
            values.len()
        ));
    }

    let mut out = String::with_capacity(template.len());
    let mut arg_idx = 0usize;
    for seg in segments {
        match seg {
            FormatSegment::Literal(lit) => out.push_str(&lit),
            FormatSegment::Placeholder => {
                out.push_str(&values[arg_idx]);
                arg_idx += 1;
            }
        }
    }
    Ok(out)
}
