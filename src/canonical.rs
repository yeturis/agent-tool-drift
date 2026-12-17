use serde_json::{Map, Value};

pub fn canonicalize(value: &Value, ignore_paths: &[String]) -> Result<Value, String> {
    let mut value = value.clone();
    for path in ignore_paths {
        validate_pointer(path)?;
        remove_path(&mut value, &decode_pointer(path));
    }
    sort_objects(&mut value);
    Ok(value)
}

pub fn validate_pointer(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    if !path.starts_with('/') {
        return Err("paths must be JSON Pointers beginning with '/' or empty".to_owned());
    }
    for token in path[1..].split('/') {
        if token.contains('~')
            && token
                .replace("~1", "")
                .replace("~0", "")
                .chars()
                .any(|character| character == '~')
        {
            return Err("only JSON Pointer escapes ~0 and ~1 are valid".to_owned());
        }
    }
    Ok(())
}

fn decode_pointer(path: &str) -> Vec<String> {
    if path.is_empty() {
        Vec::new()
    } else {
        path[1..]
            .split('/')
            .map(|token| token.replace("~1", "/").replace("~0", "~"))
            .collect()
    }
}

fn remove_path(value: &mut Value, tokens: &[String]) {
    let Some((head, tail)) = tokens.split_first() else {
        *value = Value::Null;
        return;
    };
    match value {
        Value::Object(object) if head == "*" && tail.is_empty() => object.clear(),
        Value::Object(object) if tail.is_empty() => {
            object.remove(head);
        }
        Value::Object(object) if head == "*" => {
            for child in object.values_mut() {
                remove_path(child, tail);
            }
        }
        Value::Object(object) => {
            if let Some(child) = object.get_mut(head) {
                remove_path(child, tail);
            }
        }
        Value::Array(array) if head == "*" => {
            if tail.is_empty() {
                array.clear();
            } else {
                for child in array {
                    remove_path(child, tail);
                }
            }
        }
        Value::Array(array) => {
            if let Ok(index) = head.parse::<usize>()
                && let Some(child) = array.get_mut(index)
            {
                remove_path(child, tail);
            }
        }
        _ => {}
    }
}

fn sort_objects(value: &mut Value) {
    match value {
        Value::Object(object) => {
            let old = std::mem::take(object);
            let mut entries: Vec<_> = old.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            for (_, child) in &mut entries {
                sort_objects(child);
            }
            *object = entries.into_iter().collect::<Map<String, Value>>();
        }
        Value::Array(array) => {
            for child in array {
                sort_objects(child);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn removes_pointer_fields_and_wildcards() {
        let input = json!({"items": [{"at": 1, "value": 2}, {"at": 3, "value": 4}]});
        let result = canonicalize(&input, &["/items/*/at".to_owned()]).unwrap();
        assert_eq!(result, json!({"items": [{"value": 2}, {"value": 4}]}));
    }

    #[test]
    fn rejects_non_pointer_paths() {
        assert!(validate_pointer("meta.timestamp").is_err());
    }

    #[test]
    fn final_wildcard_clears_all_members() {
        assert_eq!(
            canonicalize(&json!({"items":[1,2]}), &["/items/*".into()]).unwrap(),
            json!({"items":[]})
        );
    }
}
