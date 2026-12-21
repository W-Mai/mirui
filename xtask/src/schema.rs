use std::path::Path;

#[path = "schema/audit.rs"]
mod audit;

pub(super) fn run(args: &[String]) -> super::Result {
    match args {
        [action] if action == "sync" => apply(Path::new(&super::project_root()), true),
        [action] if action == "check" => check(),
        _ => Err("usage: cargo xtask schema <sync|check>".into()),
    }
}

pub(super) fn check() -> super::Result {
    apply(Path::new(&super::project_root()), false)
}

fn apply(root: &Path, sync: bool) -> super::Result {
    let mut findings = audit::classify(root)?;
    for (file, generated) in audit::mirrors(root)? {
        let path = root.join("mirui-schema/src").join(file);
        let existing = std::fs::read(&path);
        if existing
            .as_deref()
            .is_ok_and(|bytes| bytes == generated.as_bytes())
        {
            continue;
        }
        if sync {
            std::fs::write(&path, generated)?;
            println!("Updated {}", path.display());
        } else {
            findings.push(format!(
                "Stale {}. Run `cargo xtask schema sync`.",
                path.display()
            ));
        }
    }
    if findings.is_empty() {
        println!("Schema mirrors and core classifications are current.");
        Ok(())
    } else {
        Err(findings.join("\n").into())
    }
}

#[cfg(test)]
#[path = "../tests/unit/schema/parity.rs"]
mod parity_tests;
