use serde_json::Value;

pub fn distance(left: &Value, right: &Value) -> f64 {
    match (left, right) {
        (Value::Null, Value::Null) => 0.0,
        (Value::Bool(a), Value::Bool(b)) => f64::from(a != b),
        (Value::Number(a), Value::Number(b)) if a == b => 0.0,
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => {
                let scale = a.abs().max(b.abs()).max(1.0);
                ((a - b).abs() / scale).min(1.0)
            }
            _ => 1.0,
        },
        (Value::String(a), Value::String(b)) => f64::from(a != b),
        (Value::Array(a), Value::Array(b)) => {
            let len = a.len().max(b.len());
            if len == 0 {
                return 0.0;
            }
            let mut total = (a.len().abs_diff(b.len()) as f64).min(len as f64);
            total += a
                .iter()
                .zip(b)
                .map(|(left, right)| distance(left, right))
                .sum::<f64>();
            total / len as f64
        }
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<_> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            if keys.is_empty() {
                return 0.0;
            }
            let keys_len = keys.len();
            keys.into_iter()
                .map(|key| match (a.get(key), b.get(key)) {
                    (Some(left), Some(right)) => distance(left, right),
                    _ => 1.0,
                })
                .sum::<f64>()
                / keys_len as f64
        }
        _ => 1.0,
    }
}

pub fn noise(values: &[Value]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let mut distances = Vec::new();
    for (index, left) in values.iter().enumerate() {
        for right in &values[index + 1..] {
            distances.push(distance(left, right));
        }
    }
    median(&mut distances)
}

pub fn medoid(values: &[Value]) -> Option<&Value> {
    if values.is_empty() {
        return None;
    }
    values.iter().min_by(|left, right| {
        let left_score: f64 = values.iter().map(|other| distance(left, other)).sum();
        let right_score: f64 = values.iter().map(|other| distance(right, other)).sum();
        left_score
            .partial_cmp(&right_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn equal_documents_have_zero_distance() {
        assert_eq!(distance(&json!({"b": [1, 2]}), &json!({"b": [1, 2]})), 0.0);
    }

    #[test]
    fn changed_nested_value_increases_distance() {
        let result = distance(
            &json!({"a": 1, "b": {"c": 2}}),
            &json!({"a": 1, "b": {"c": 3}}),
        );
        assert!(result > 0.0 && result < 1.0);
    }

    #[test]
    fn noise_is_median_pairwise_distance() {
        assert_eq!(
            noise(&[json!({"x": 1}), json!({"x": 1}), json!({"x": 2})]),
            0.5
        );
    }

    #[test]
    fn disjoint_objects_have_distance_one() {
        assert_eq!(distance(&json!({"a":1}), &json!({"b":2})), 1.0);
    }
}
