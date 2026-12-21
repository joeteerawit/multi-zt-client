//! What Copy gives for a Kubernetes cluster: a command that adds the Connection's proxy to the
//! cluster in the person's kubeconfig. The app never edits kubeconfig files itself.

/// A command for a POSIX shell (and zsh). It lists the clusters in the kubeconfig, and for
/// each one whose server is `server` (a trailing slash aside) runs
/// `kubectl config set-cluster <name> --proxy-url=<proxy>`. If none has that server it
/// changes nothing and says so. The server comes from an imported file, so it is only ever a
/// single-quoted value, never part of the command.
pub fn proxy_command(server: &str, socks_port: u16) -> String {
    let server = quote(server);
    let proxy = quote(&format!("socks5://127.0.0.1:{socks_port}"));
    format!(
        "server={server} proxy={proxy}; \
         if ! command -v kubectl >/dev/null 2>&1; then echo 'kubectl was not found. Nothing was changed.'; \
         else kubectl config view -o jsonpath='{{range .clusters[*]}}{{.name}}{{\"\\t\"}}{{.cluster.server}}{{\"\\n\"}}{{end}}' | \
         {{ found=0; tab=$(printf '\\t'); \
         while IFS=\"$tab\" read -r name address; do \
         if [ \"${{address%/}}\" = \"${{server%/}}\" ]; then \
         kubectl config set-cluster \"$name\" --proxy-url=\"$proxy\" </dev/null && found=$((found + 1)); \
         fi; done; \
         if [ \"$found\" -eq 0 ]; then echo \"No cluster in your kubeconfig has the server $server. Nothing was changed.\"; fi; }}; fi"
    )
}

/// `'…'` with each `'` written as `'\''`: the shell takes everything inside literally.
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    const KUBECONFIG: &str = r#"apiVersion: v1
kind: Config
clusters:
- name: acme-staging
  cluster:
    server: https://k8s-staging.internal.acme.example:6443
- name: acme staging copy
  cluster:
    server: https://k8s-staging.internal.acme.example:6443/
- name: globex
  cluster:
    server: https://k8s.globex.example
contexts: []
users: []
current-context: ""
"#;

    /// The real kubectl, if this Mac has one. It only ever sees a kubeconfig in a temporary
    /// directory.
    fn kubectl() -> Option<String> {
        let output = Command::new("/bin/sh")
            .args(["-c", "command -v kubectl"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn run(shell: &str, command: &str, dir: &Path, path: &str) -> String {
        let output = Command::new(shell)
            .args(["-c", command])
            .env_clear()
            .env("PATH", path)
            .env("HOME", dir)
            .env("KUBECONFIG", dir.join("config"))
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn proxies(dir: &Path) -> String {
        fs::read_to_string(dir.join("config"))
            .unwrap()
            .lines()
            .filter(|line| line.contains("proxy-url"))
            .map(|line| line.trim().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn sets_the_proxy_on_every_cluster_with_the_server() {
        let Some(kubectl) = kubectl() else {
            eprintln!("kubectl is not installed; skipped");
            return;
        };
        let bin = Path::new(&kubectl).parent().unwrap().to_str().unwrap();
        let path = format!("{bin}:/usr/bin:/bin");
        for shell in ["/bin/sh", "/bin/zsh"] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("config"), KUBECONFIG).unwrap();

            let said = run(
                shell,
                &proxy_command("https://k8s-staging.internal.acme.example:6443", 41001),
                dir.path(),
                &path,
            );

            assert!(
                said.contains("Cluster \"acme-staging\" set."),
                "{shell}: {said}"
            );
            assert!(
                said.contains("Cluster \"acme staging copy\" set."),
                "{shell}: {said}"
            );
            assert_eq!(
                proxies(dir.path()),
                "proxy-url: socks5://127.0.0.1:41001\nproxy-url: socks5://127.0.0.1:41001",
                "{shell}: only the two Acme clusters"
            );
        }
    }

    #[test]
    fn changes_nothing_when_no_cluster_has_the_server() {
        let Some(kubectl) = kubectl() else {
            eprintln!("kubectl is not installed; skipped");
            return;
        };
        let bin = Path::new(&kubectl).parent().unwrap().to_str().unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config"), KUBECONFIG).unwrap();

        let said = run(
            "/bin/sh",
            &proxy_command("https://k8s-prod.internal.acme.example:6443", 41002),
            dir.path(),
            &format!("{bin}:/usr/bin:/bin"),
        );

        assert_eq!(
            said.trim(),
            "No cluster in your kubeconfig has the server \
             https://k8s-prod.internal.acme.example:6443. Nothing was changed."
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("config")).unwrap(),
            KUBECONFIG
        );
    }

    #[test]
    fn a_hostile_server_stays_a_value() {
        let dir = tempfile::tempdir().unwrap();
        // A kubectl that lists no cluster, so the command reaches its message.
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("kubectl"), "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(bin.join("kubectl"), fs::Permissions::from_mode(0o755)).unwrap();
        let hostile = "https://a.example/'; touch pwned; echo '$(touch pwned2)`touch pwned3`";

        for shell in ["/bin/sh", "/bin/zsh"] {
            let said = run(
                shell,
                &proxy_command(hostile, 41001),
                dir.path(),
                &format!("{}:/usr/bin:/bin", bin.display()),
            );

            assert!(said.contains(hostile), "{shell}: {said}");
            for file in ["pwned", "pwned2", "pwned3"] {
                assert!(!dir.path().join(file).exists(), "{shell}: {file}");
            }
        }
    }
}
