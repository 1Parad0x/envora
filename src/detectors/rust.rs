use super::*;

impl Context<'_> {
    pub(super) fn rust(&mut self, s: &mut Scope, mut reqs: Vec<Requirement>) {
        if let Some(data) = self.toml("Cargo.toml", s) {
            let workspace = data.get("workspace");
            let package = data.get("package");
            if workspace.is_none() && package.is_none() {
                s.issue("Cargo.toml", "Missing package or workspace table.")
            }
            if let Some(ws) = workspace {
                let count = ws
                    .get("members")
                    .and_then(|v| v.as_array())
                    .map_or(0, Vec::len);
                s.push(
                    "ED004",
                    "project",
                    "Cargo workspace",
                    Info,
                    &format!("{count} member patterns."),
                    "Cargo.toml",
                );
            }
            if !s.project.stacks.contains(&"node")
                && let Some(name) = package
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .filter(|n| !n.trim().is_empty())
            {
                s.project.name = crate::model::clean(name)
            }
            for meta in [package, workspace.and_then(|w| w.get("package"))]
                .into_iter()
                .flatten()
            {
                if let Some(v) = meta.get("rust-version") {
                    if v.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                        // Resolve inheritance only inside the selected scan root.
                        if workspace.is_none() {
                            let inherited = self
                                .dir
                                .ancestors()
                                .skip(1)
                                .take_while(|dir| dir.starts_with(self.root))
                                .filter_map(|dir| {
                                    crate::discovery::bounded(&dir.join("Cargo.toml")).ok()
                                })
                                .filter_map(|raw| toml::from_str::<toml::Value>(&raw).ok())
                                .find(|data| data.get("workspace").is_some());
                            let minimum = inherited
                                .as_ref()
                                .and_then(|d| d.get("workspace"))
                                .and_then(|w| w.get("package"))
                                .and_then(|p| p.get("rust-version"))
                                .and_then(toml::Value::as_str);
                            reqs.push(Requirement::rust(
                                "workspace Cargo.toml",
                                minimum.unwrap_or(""),
                                false,
                            ))
                        }
                    } else {
                        reqs.push(Requirement::rust(
                            "Cargo.toml",
                            v.as_str().unwrap_or(""),
                            false,
                        ))
                    }
                }
            }
        }
        for file in ["rust-toolchain.toml", "rust-toolchain"] {
            if let Some(raw) = read(self.dir, file, s) {
                if file == "rust-toolchain" && !raw.trim_start().starts_with('[') {
                    reqs.push(Requirement::rust(file, &raw, true));
                } else if let Ok(v) = toml::from_str::<toml::Value>(&raw)
                    && let Some(toolchain) = v.get("toolchain")
                {
                    if let Some(channel) = toolchain.get("channel").and_then(|v| v.as_str()) {
                        reqs.push(Requirement::rust(file, channel, true))
                    }
                    if let Some(c) = toolchain.get("components").and_then(|v| v.as_array()) {
                        s.push(
                            "ED004",
                            "project",
                            "Components",
                            Info,
                            &format!("{} requested. Installation unverified.", c.len()),
                            file,
                        );
                    }
                } else {
                    s.issue(file, "Invalid toolchain manifest.")
                }
            }
        }
        evaluate(s, "rustc", self.probes.get("rustc"), &reqs, false, true);
        evaluate(s, "Cargo", self.probes.get("cargo"), &[], true, true);
        if self.has("rust-toolchain.toml") || self.has("rust-toolchain") {
            evaluate(s, "rustup", self.probes.get("rustup"), &[], false, false);
        }
    }
}
