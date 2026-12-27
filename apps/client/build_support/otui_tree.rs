use std::collections::BTreeMap;
pub(super) type Props = BTreeMap<String, String>;
#[derive(Default, Debug, Clone, PartialEq)]
pub(super) struct Widget {
    pub(super) kind: String,
    pub(super) props: Props,
    pub(super) children: Vec<Widget>,
}

pub(super) fn parse(text: &str) -> Result<Widget, String> {
    let mut root = Widget::default();
    let mut path = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let raw = line.trim();
        if raw.is_empty() || raw.starts_with("//") {
            continue;
        }
        let n = line.len() - line.trim_start().len();
        let err = || format!("OTUI line {}: {}", i + 1, raw);
        if n % 2 != 0 || n / 2 > path.len() || line.contains('\t') {
            return Err(err());
        }
        path.truncate(n / 2);
        let mut node = &mut root;
        for &idx in &path {
            node = &mut node.children[idx];
        }
        if let Some((key, val)) = raw.split_once(':')
            && !val.trim().is_empty()
        {
            if n == 0
                || node
                    .props
                    .insert(key.trim().to_owned(), val.trim().to_owned())
                    .is_some()
            {
                return Err(err());
            }
        } else {
            path.push(node.children.len());
            node.children.push(Widget {
                kind: raw.trim_end_matches(':').to_owned(),
                ..Default::default()
            });
        }
    }
    Ok(root)
}
impl Widget {
    pub(super) fn child(&self, name: &str) -> Result<&Self, String> {
        let mut found = self
            .children
            .iter()
            .filter(|w| w.kind == name || w.props.get("id").is_some_and(|id| id == name));
        let result = found.next().ok_or_else(|| format!("OTUI missing {name}"))?;
        if found.next().is_some() {
            return Err(format!("OTUI ambiguous {name}"));
        }
        Ok(result)
    }
}
