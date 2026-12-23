//! The repository settings of a project, as the database checks them.

/// `owner/name`, each part of ASCII letters, digits, `_`, `.` and `-`, but not `.` or `..`.
/// The database check allows those two.
pub fn is_valid_repository(repository: &str) -> bool {
    repository.split_once('/').is_some_and(|parts| {
        <[&str; 2]>::from(parts)
            .iter()
            .all(|part| is_name(part) && !matches!(*part, "." | ".."))
    })
}

/// A workflow file name, without a directory, ending in `.yml` or `.yaml`.
pub fn is_valid_ci_workflow(file: &str) -> bool {
    file.strip_suffix(".yml")
        .or_else(|| file.strip_suffix(".yaml"))
        .is_some_and(is_name)
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
