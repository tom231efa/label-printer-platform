#[test]
fn nested_sensitive_and_debug_files_are_excluded_after_source_directories() {
    let rules: Vec<_> = include_str!("../.dockerignore")
        .lines()
        .map(str::trim)
        .collect();
    let last_include = rules
        .iter()
        .rposition(|rule| rule.starts_with('!'))
        .unwrap();
    for pattern in [
        ".env*", "*.key", "*.pem", "*.p12", "*.pfx", "*.db", "*.db-wal", "*.db-shm", "*.log",
        "*.pcap*", ".agent", ".secrets",
    ] {
        let recursive = format!("**/{pattern}");
        assert!(
            rules[last_include + 1..]
                .iter()
                .any(|r| r.trim_end_matches('/') == recursive),
            "missing final recursive exclusion for {pattern}"
        );
    }
}

fn is_pinned_image(reference: &str) -> bool {
    let Some((repo_tag, digest)) = reference.split_once("@sha256:") else {
        return false;
    };
    let Some((repo, tag)) = repo_tag.rsplit_once(':') else {
        return false;
    };
    !repo.is_empty()
        && !tag.is_empty()
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[test]
fn container_images_are_pinned_by_tag_and_sha256_digest() {
    let from_refs: Vec<_> = include_str!("../Dockerfile")
        .lines()
        .map(str::trim)
        .filter_map(|line| {
            let rest = line.strip_prefix("FROM ")?;
            rest.split_whitespace().find(|tok| !tok.starts_with("--"))
        })
        .collect();
    assert!(
        from_refs.len() >= 3,
        "expected three-stage Dockerfile FROM lines (frontend, rust builder, runtime)"
    );
    for reference in from_refs {
        assert!(
            is_pinned_image(reference),
            "Dockerfile base image must pin tag@sha256 digest: {reference}"
        );
    }

    let compose_images: Vec<_> = [
        include_str!("../compose.yaml"),
        include_str!("../compose.public.yaml"),
    ]
    .into_iter()
    .flat_map(str::lines)
    .map(str::trim)
    .filter_map(|line| line.strip_prefix("image:"))
    .map(|v| v.trim().trim_matches(['"', '\'']))
    .collect();
    assert!(
        !compose_images.is_empty(),
        "expected gateway image in compose.public.yaml"
    );
    for reference in compose_images {
        assert!(
            is_pinned_image(reference),
            "Compose image must pin tag@sha256 digest: {reference}"
        );
    }
}

#[test]
fn frontend_stage_uses_locked_no_script_install_and_runtime_has_no_node() {
    let dockerfile = include_str!("../Dockerfile");
    assert!(
        dockerfile.contains("AS frontend-builder"),
        "Dockerfile must define a dedicated frontend-builder stage"
    );
    assert!(
        dockerfile.contains("pnpm install --frozen-lockfile --ignore-scripts"),
        "frontend-builder must install dependencies with --frozen-lockfile --ignore-scripts"
    );
    assert!(
        dockerfile.contains("ENV LP_REQUIRE_COLOR_EDITOR=1"),
        "Rust builder stage must enforce LP_REQUIRE_COLOR_EDITOR=1"
    );
    assert!(
        dockerfile.contains("COPY --from=frontend-builder /app/frontend/color-editor/dist"),
        "Rust builder stage must copy built color-editor dist from frontend-builder"
    );

    let lines: Vec<_> = dockerfile.lines().map(str::trim).collect();
    let last_from = lines
        .iter()
        .rposition(|line| line.starts_with("FROM "))
        .unwrap();
    let runtime_stage = lines[last_from + 1..].join("\n").to_ascii_lowercase();
    for forbidden in ["frontend-builder", "node", "pnpm", "frontend/color-editor"] {
        assert!(
            !runtime_stage.contains(forbidden),
            "runtime image stage must not reference {forbidden}"
        );
    }
}

#[test]
fn dockerignore_allows_frontend_sources_but_excludes_build_outputs_and_node_modules() {
    let rules: Vec<_> = include_str!("../.dockerignore")
        .lines()
        .map(str::trim)
        .collect();
    let last_include = rules
        .iter()
        .rposition(|rule| rule.starts_with('!'))
        .unwrap();

    for required in [
        "!build.rs",
        "!frontend/color-editor/package.json",
        "!frontend/color-editor/pnpm-lock.yaml",
        "!frontend/color-editor/pnpm-workspace.yaml",
        "!frontend/color-editor/tsconfig.json",
        "!frontend/color-editor/vite.config.ts",
        "!frontend/color-editor/src/**",
    ] {
        assert!(
            rules.contains(&required),
            ".dockerignore missing required allow rule: {required}"
        );
    }

    for rule in rules.iter().filter(|r| r.starts_with('!')) {
        assert!(
            !rule.contains("node_modules") && !rule.contains("frontend/color-editor/dist"),
            ".dockerignore must never allow node_modules or dist: {rule}"
        );
    }

    for excluded in ["**/node_modules", "frontend/color-editor/dist"] {
        assert!(
            rules[last_include + 1..]
                .iter()
                .any(|r| r.trim_end_matches('/') == excluded),
            "missing final exclusion for {excluded}"
        );
    }
}

#[test]
fn docker_context_and_image_include_license_and_full_third_party_notices() {
    let rules: Vec<_> = include_str!("../.dockerignore")
        .lines()
        .map(str::trim)
        .collect();
    for required in [
        "!LICENSE",
        "!THIRD-PARTY-LICENSES.md",
        "!THIRD-PARTY-NOTICES.txt",
    ] {
        assert!(
            rules.contains(&required),
            ".dockerignore missing required license allow rule: {required}"
        );
    }

    let dockerfile = include_str!("../Dockerfile");
    assert!(
        dockerfile.contains("install -m 0644 LICENSE /out/LICENSE"),
        "agent-builder must copy LICENSE to /out"
    );
    assert!(
        dockerfile.contains("install -m 0644 THIRD-PARTY-NOTICES.txt /out/THIRD-PARTY-NOTICES.txt"),
        "agent-builder must copy THIRD-PARTY-NOTICES.txt to /out"
    );
    assert!(
        dockerfile.contains("LICENSE THIRD-PARTY-NOTICES.txt > SHA256SUMS"),
        "agent-builder must include LICENSE and THIRD-PARTY-NOTICES.txt in SHA256SUMS"
    );
    assert!(
        dockerfile.contains(
            "COPY LICENSE THIRD-PARTY-LICENSES.md THIRD-PARTY-NOTICES.txt /usr/share/doc/label-printer-platform/"
        ),
        "runtime image must ship LICENSE, THIRD-PARTY-LICENSES.md, and THIRD-PARTY-NOTICES.txt"
    );
}
