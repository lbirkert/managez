//! Docker Engine detection, container management, and filesystem helpers.

use super::*;

#[derive(Clone)]
pub(super) struct DockerClient {
    pub(super) http: reqwest::Client,
    pub(super) base: String,
    pub(super) endpoint: String,
}

impl DockerClient {
    pub(super) async fn connect() -> Option<Self> {
        let endpoints = docker_endpoints();
        for endpoint in endpoints {
            if let Some(client) = Self::from_endpoint(&endpoint).await {
                tracing::info!(%endpoint, "detected Docker endpoint");
                return Some(client);
            }
        }
        tracing::debug!("no reachable Docker endpoint found");
        None
    }

    pub(super) async fn from_endpoint(endpoint: &str) -> Option<Self> {
        let (http, base) = if let Some(path) = endpoint.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                let client = reqwest::Client::builder()
                    .unix_socket(path)
                    .timeout(Duration::from_secs(2))
                    .build()
                    .ok()?;
                (client, "http://localhost".to_owned())
            }
            #[cfg(not(unix))]
            {
                let _ = path;
                return None;
            }
        } else if let Some(rest) = endpoint.strip_prefix("tcp://") {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .ok()?;
            (client, format!("http://{rest}"))
        } else {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .ok()?;
            (client, endpoint.trim_end_matches('/').to_owned())
        };
        let client = Self {
            http,
            base,
            endpoint: endpoint.to_owned(),
        };
        match client.get_json("/version").await {
            Ok(_) => Some(client),
            Err(_) => None,
        }
    }

    pub(super) fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    pub(super) async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self
            .http
            .get(self.url(path))
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !response.status().is_success() {
            return Err(format!("Docker API returned {}", response.status()));
        }
        response.json().await.map_err(|err| err.to_string())
    }

    pub(super) async fn collect(&self) -> Result<VirtualizationSnapshot, String> {
        let version_json = self.get_json("/version").await.ok();
        let version = version_json
            .as_ref()
            .and_then(|value| value["Version"].as_str().map(str::to_owned));
        let info = self.collect_info(version_json.as_ref()).await;
        let containers = self
            .get_json("/containers/json?all=true")
            .await
            .map_err(|err| format!("failed to list containers: {err}"))?;
        let items = containers
            .as_array()
            .ok_or_else(|| "unexpected Docker container list response".to_owned())?;

        let mut resources = futures_util::stream::iter(items.iter().cloned())
            .map(|item| {
                let client = self.clone();
                async move { client.collect_container(&item).await }
            })
            .buffer_unordered(6)
            .filter_map(|resource| async move { resource })
            .collect::<Vec<_>>()
            .await;

        resources.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(VirtualizationSnapshot {
            provider: "docker".to_owned(),
            provider_version: version,
            info,
            resources,
        })
    }

    pub(super) async fn collect_container(&self, item: &Value) -> Option<VirtualResource> {
        let full_id = item["Id"].as_str()?;
        let state_raw = item["State"].as_str().unwrap_or("unknown");
        let state = match state_raw {
            "running" => ResourceState::Running,
            "paused" => ResourceState::Paused,
            "exited" | "created" | "dead" | "removing" => ResourceState::Stopped,
            _ => ResourceState::Unknown,
        };
        let name = item["Names"]
            .as_array()
            .and_then(|names| names.first())
            .and_then(Value::as_str)
            .map(|name| name.trim_start_matches('/').to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| full_id.chars().take(12).collect());
        let image = item["Image"].as_str().map(str::to_owned);
        let status = item["Status"].as_str().map(str::to_owned);

        let mut resource = VirtualResource {
            id: full_id.to_owned(),
            name,
            kind: "container".to_owned(),
            state,
            status,
            cpu_percent: None,
            memory_used_bytes: None,
            memory_total_bytes: None,
            disk_used_bytes: None,
            disk_total_bytes: None,
            uptime_seconds: None,
            node: None,
            image,
            vmid: None,
            ports: Vec::new(),
        };

        if state == ResourceState::Running {
            if let Ok(stats) = self
                .get_json(&format!("/containers/{full_id}/stats?stream=false"))
                .await
            {
                apply_docker_stats(&mut resource, &stats);
            }
        }
        if let Ok(inspect) = self
            .get_json(&format!("/containers/{full_id}/json?size=1"))
            .await
        {
            apply_docker_inspect(&mut resource, &inspect);
        }
        Some(resource)
    }

    pub(super) async fn collect_info(
        &self,
        version_json: Option<&Value>,
    ) -> Vec<VirtualizationInfoField> {
        let mut fields = Vec::new();
        push_info(&mut fields, "Endpoint", &self.endpoint);
        if let Some(value) = version_json
            .and_then(|value| value["ApiVersion"].as_str())
            .filter(|value| !value.is_empty())
        {
            push_info(&mut fields, "API version", value);
        }
        if let Ok(info) = self.get_json("/info").await {
            if let Some(value) = info["OperatingSystem"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Operating system", value);
            }
            if let Some(value) = info["Architecture"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Architecture", value);
            }
            if let Some(value) = info["KernelVersion"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Kernel version", value);
            }
            if let Some(value) = info["Driver"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Storage driver", value);
            }
            if let Some(value) = info["DockerRootDir"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Docker root dir", value);
            }
            if let Some(cpus) = info["NCPU"].as_u64() {
                push_info(&mut fields, "CPUs", &cpus.to_string());
            }
            if let Some(memory) = info["MemTotal"].as_u64().filter(|value| *value > 0) {
                push_info(&mut fields, "Memory", &format_bytes(memory));
            }
            if let Some(count) = info["Containers"].as_u64() {
                let running = info["ContainersRunning"].as_u64().unwrap_or(0);
                push_info(
                    &mut fields,
                    "Containers",
                    &format!("{running} running / {count} total"),
                );
            }
        }
        fields
    }

    pub(super) async fn list_images(&self) -> Result<Vec<DockerImage>, String> {
        let value = self
            .get_json("/images/json")
            .await
            .map_err(|err| format!("failed to list Docker images: {err}"))?;
        Ok(parse_docker_images(&value))
    }

    pub(super) async fn create_container(
        &self,
        config: &DockerContainerConfig,
        replace_id: Option<&str>,
    ) -> Result<String, String> {
        let mut config = config.clone();
        config.image = config.image.trim().to_owned();
        if config.image.is_empty() {
            return Err("an image is required".to_owned());
        }
        let mut old = None;
        if let Some(old_id) = replace_id {
            let inspect = self
                .get_json(&format!("/containers/{old_id}/json"))
                .await
                .map_err(|err| format!("could not inspect existing container: {err}"))?;
            let old_name = inspect["Name"]
                .as_str()
                .map(|name| name.trim_start_matches('/').to_owned())
                .filter(|name| !name.is_empty())
                .ok_or_else(|| "existing container is missing its name".to_owned())?;
            if config
                .name
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                config.name = Some(old_name.clone());
            }
            old = Some((
                old_id.to_owned(),
                old_name,
                inspect["State"]["Running"].as_bool().unwrap_or(false),
            ));
        }
        let body = docker_create_body(&config)?;
        let desired_name = config
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);

        // Keep the old container alive until its replacement exists so a bad
        // image or configuration never destroys it.
        let mut backup_name = None;
        if let (Some(old_id), Some(old_name), Some(name)) = (
            replace_id,
            old.as_ref().map(|old| old.1.as_str()),
            desired_name.as_deref(),
        ) {
            if old_name == name {
                let backup = format!("{old_name}-managez-old-{}", now_epoch());
                self.rename_container(old_id, &backup).await?;
                backup_name = Some(backup);
            }
        }

        let created_id = match self
            .create_container_with_pull(&body, desired_name.as_deref(), &config.image)
            .await
        {
            Ok(id) => id,
            Err(err) => {
                if let (Some(old_id), Some((_, old_name, _))) = (replace_id, old.as_ref()) {
                    if backup_name.is_some() {
                        let _ = self.rename_container(old_id, old_name).await;
                    }
                }
                return Err(err);
            }
        };
        if let Some((old_id, old_name, running)) = old {
            if running {
                let stop = self
                    .http
                    .post(self.url(&format!("/containers/{old_id}/stop?t=10")))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await;
                let stopped = match stop {
                    Ok(response) => {
                        response.status().is_success() || response.status().as_u16() == 304
                    }
                    Err(err) => {
                        return Err(format!("could not stop container before update: {err}"));
                    }
                };
                if !stopped {
                    let _ = self.remove_container(&created_id, true).await;
                    if backup_name.is_some() {
                        let _ = self.rename_container(&old_id, &old_name).await;
                        let _ = self
                            .http
                            .post(self.url(&format!("/containers/{old_id}/start")))
                            .timeout(Duration::from_secs(30))
                            .send()
                            .await;
                    }
                    return Err("could not stop container before update".to_owned());
                }
            }
            if let Err(err) = self.remove_container(&old_id, true).await {
                let _ = self.remove_container(&created_id, true).await;
                if backup_name.is_some() {
                    let _ = self.rename_container(&old_id, &old_name).await;
                    let _ = self
                        .http
                        .post(self.url(&format!("/containers/{old_id}/start")))
                        .timeout(Duration::from_secs(30))
                        .send()
                        .await;
                }
                return Err(err);
            }
            if running {
                match self
                    .http
                    .post(self.url(&format!("/containers/{created_id}/start")))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                {
                    Ok(response)
                        if response.status().is_success() || response.status().as_u16() == 304 => {}
                    Ok(response) => tracing::warn!(
                        status = %response.status(),
                        "updated container did not restart automatically"
                    ),
                    Err(err) => tracing::warn!(
                        error = %err,
                        "updated container did not restart automatically"
                    ),
                }
            }
        }
        Ok(created_id)
    }

    pub(super) async fn create_container_with_pull(
        &self,
        body: &Value,
        name: Option<&str>,
        image: &str,
    ) -> Result<String, String> {
        let mut response = self.create_container_request(body, name).await?;
        if response.status().as_u16() == 404 {
            self.pull_image(image).await?;
            response = self.create_container_request(body, name).await?;
        }
        let status = response.status();
        if !status.is_success() {
            let response_body = response.text().await.unwrap_or_default();
            return Err(format!(
                "Docker could not create container: {status}: {response_body}"
            ));
        }
        let created: Value = response
            .json()
            .await
            .map_err(|err| format!("invalid Docker create response: {err}"))?;
        created["Id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Docker did not return a container id".to_owned())
    }

    pub(super) async fn rename_container(
        &self,
        resource_id: &str,
        name: &str,
    ) -> Result<(), String> {
        let response = self
            .http
            .post(self.url(&format!("/containers/{resource_id}/rename")))
            .query(&[("name", name)])
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|err| format!("could not rename container: {err}"))?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 204 {
            Ok(())
        } else {
            let body = response.text().await.unwrap_or_default();
            Err(format!(
                "Docker could not rename container: {status}: {body}"
            ))
        }
    }

    pub(super) async fn create_container_request(
        &self,
        body: &Value,
        name: Option<&str>,
    ) -> Result<reqwest::Response, String> {
        let mut request = self
            .http
            .post(self.url("/containers/create"))
            .timeout(Duration::from_secs(30))
            .json(body);
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            request = request.query(&[("name", name)]);
        }
        request.send().await.map_err(|err| err.to_string())
    }

    pub(super) async fn inspect_container_config(
        &self,
        resource_id: &str,
    ) -> Result<DockerContainerConfig, String> {
        let value = self
            .get_json(&format!("/containers/{resource_id}/json"))
            .await?;
        Ok(docker_config_from_inspect(&value))
    }

    pub(super) async fn exec(
        &self,
        resource_id: &str,
        script: &str,
        args: &[&str],
    ) -> Result<(i32, String), String> {
        let mut command = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            script.to_owned(),
            "sh".to_owned(),
        ];
        command.extend(args.iter().map(|arg| (*arg).to_owned()));
        let created = self
            .http
            .post(self.url(&format!("/containers/{resource_id}/exec")))
            .timeout(Duration::from_secs(10))
            .json(&json!({
                "AttachStdout": true,
                "AttachStderr": true,
                "Tty": false,
                "Cmd": command,
            }))
            .send()
            .await
            .map_err(|err| format!("could not create exec: {err}"))?;
        let status = created.status();
        let value: Value = created
            .json()
            .await
            .map_err(|err| format!("invalid exec response: {err}"))?;
        if !status.is_success() {
            return Err(format!("Docker exec failed: {status}: {value}"));
        }
        let exec_id = value["Id"]
            .as_str()
            .ok_or_else(|| "Docker did not return an exec id".to_owned())?;
        let started = self
            .http
            .post(self.url(&format!("/exec/{exec_id}/start")))
            .timeout(Duration::from_secs(30))
            .json(&json!({ "Detach": false, "Tty": false }))
            .send()
            .await
            .map_err(|err| format!("could not start exec: {err}"))?;
        let status = started.status();
        let bytes = started
            .bytes()
            .await
            .map_err(|err| format!("could not read exec output: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker exec failed: {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        let mut exit_code = 0i32;
        if let Ok(inspect) = self.get_json(&format!("/exec/{exec_id}/json")).await {
            exit_code = inspect["ExitCode"].as_i64().unwrap_or(0) as i32;
        }
        Ok((exit_code, parse_docker_logs(&bytes)))
    }

    pub(super) async fn archive_get(
        &self,
        resource_id: &str,
        path: &str,
    ) -> Result<Vec<u8>, String> {
        let response = self
            .http
            .get(self.url(&format!("/containers/{resource_id}/archive")))
            .query(&[("path", path)])
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|err| format!("could not read container archive: {err}"))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|err| format!("could not read container archive: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker archive returned {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        Ok(bytes.to_vec())
    }

    pub(super) async fn archive_put(
        &self,
        resource_id: &str,
        parent: &str,
        name: &str,
        data: &[u8],
    ) -> Result<(), String> {
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return Err("invalid file name".to_owned());
        }
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(now_epoch());
            header
                .set_path(name)
                .map_err(|err| format!("invalid file name: {err}"))?;
            header.set_cksum();
            builder
                .append(&header, data)
                .map_err(|err| err.to_string())?;
            builder.finish().map_err(|err| err.to_string())?;
        }
        let response = self
            .http
            .put(self.url(&format!("/containers/{resource_id}/archive")))
            .query(&[("path", parent)])
            .header(reqwest::header::CONTENT_TYPE, "application/x-tar")
            .body(tar_bytes)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|err| format!("could not write container file: {err}"))?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            let body = response.text().await.unwrap_or_default();
            Err(format!("Docker archive upload returned {status}: {body}"))
        }
    }

    pub(super) async fn file_list(
        &self,
        resource_id: &str,
        path: &str,
    ) -> Result<Vec<FileEntry>, String> {
        let script = r#"cd -- "$1" 2>/dev/null || { echo 'path not found' >&2; exit 1; }
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ] && [ ! -L "$f" ]; then t=d; else t=f; fi
  s=0
  if [ -f "$f" ]; then s=$(wc -c < "$f" 2>/dev/null || echo 0); fi
  m=$(date -r "$f" +%s 2>/dev/null || echo 0)
  printf '%s\t%s\t%s\t%s\n' "$t" "$s" "$m" "$f"
done"#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                format!("could not list container path: {path}")
            } else {
                output.trim().to_owned()
            });
        }
        let mut entries = Vec::new();
        for line in output.lines() {
            let mut parts = line.splitn(4, '\t');
            let kind = parts.next().unwrap_or("f");
            let size = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let modified = parts
                .next()
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|v| *v > 0);
            let Some(name) = parts.next() else { continue };
            if name.is_empty() {
                continue;
            }
            let entry_path = join_container_path(path, name);
            entries.push(FileEntry {
                name: name.to_owned(),
                path: entry_path,
                is_dir: kind == "d",
                size,
                modified,
            });
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    pub(super) async fn file_read(&self, resource_id: &str, path: &str) -> Result<Vec<u8>, String> {
        let bytes = self.archive_get(resource_id, path).await?;
        let mut archive = tar::Archive::new(Cursor::new(bytes));
        let entries = archive.entries().map_err(|err| err.to_string())?;
        for entry in entries {
            let mut entry = entry.map_err(|err| err.to_string())?;
            if entry.header().entry_type().is_dir() {
                return Err("path is a directory".to_owned());
            }
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map_err(|err| err.to_string())?;
            if data.len() > 4 * 1024 * 1024 {
                return Err("file is too large to open in the editor (max 4 MB)".to_owned());
            }
            return Ok(data);
        }
        Err("file not found".to_owned())
    }

    pub(super) async fn file_write(
        &self,
        resource_id: &str,
        path: &str,
        data: &[u8],
    ) -> Result<(), String> {
        let (parent, name) = split_container_path(path)?;
        self.archive_put(resource_id, parent, name, data).await
    }

    pub(super) async fn file_create_file(
        &self,
        resource_id: &str,
        path: &str,
    ) -> Result<(), String> {
        let script =
            r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi"#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(output.trim().to_owned());
        }
        self.file_write(resource_id, path, b"").await
    }

    pub(super) async fn file_mkdir(&self, resource_id: &str, path: &str) -> Result<(), String> {
        let script = r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi
mkdir -p -- "$1""#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not create directory".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    pub(super) async fn file_delete(&self, resource_id: &str, path: &str) -> Result<(), String> {
        if path.trim() == "/" || path.trim().is_empty() {
            return Err("refusing to delete the root directory".to_owned());
        }
        let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'path does not exist' >&2; exit 1; fi
rm -rf -- "$1""#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not delete path".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    pub(super) async fn file_transfer(
        &self,
        resource_id: &str,
        from_path: &str,
        to_path: &str,
        copy: bool,
    ) -> Result<(), String> {
        if copy {
            let from = join_container_path("/", from_path.trim_start_matches('/'));
            let to = join_container_path("/", to_path.trim_start_matches('/'));
            if to.starts_with(&format!("{from}/")) {
                return Err("cannot copy a path into itself".to_owned());
            }
        }
        let script = if copy {
            r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
cp -a -- "$1" "$2""#
        } else {
            r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
mv -- "$1" "$2""#
        };
        let (code, output) = self
            .exec(resource_id, script, &[from_path, to_path])
            .await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not transfer path".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    pub(super) async fn pull_image(&self, image: &str) -> Result<(), String> {
        let response = self
            .http
            .post(self.url("/images/create"))
            .query(&[("fromImage", image)])
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|err| format!("could not pull Docker image: {err}"))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("Docker image pull failed: {status}: {body}"));
        }
        for line in body.lines() {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                if let Some(error) = value["error"].as_str().filter(|error| !error.is_empty()) {
                    return Err(format!("Docker image pull failed: {error}"));
                }
            }
        }
        Ok(())
    }

    pub(super) async fn remove_container(
        &self,
        resource_id: &str,
        force: bool,
    ) -> Result<(), String> {
        let url = self.url(&format!("/containers/{resource_id}"));
        let response = self
            .http
            .delete(url)
            .query(&[("force", if force { "true" } else { "false" })])
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            Err(format!(
                "Docker could not remove container: {status}: {body}"
            ))
        }
    }

    pub(super) async fn logs(&self, resource_id: &str, tail: u32) -> Result<String, String> {
        let response = self
            .http
            .get(self.url(&format!("/containers/{resource_id}/logs")))
            .query(&[
                ("stdout", "1"),
                ("stderr", "1"),
                ("tail", &tail.to_string()),
                ("timestamps", "0"),
            ])
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|err| format!("failed to read Docker logs: {err}"))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|err| format!("failed to read Docker logs: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker logs returned {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        Ok(parse_docker_logs(&bytes))
    }

    pub(super) async fn perform_action(
        &self,
        resource_id: &str,
        action: ResourceAction,
    ) -> Result<(), String> {
        let verb = match action {
            ResourceAction::Start => "start",
            ResourceAction::Stop => "stop",
            ResourceAction::Restart => "restart",
        };
        let mut url = self.url(&format!("/containers/{resource_id}/{verb}"));
        if matches!(action, ResourceAction::Stop) {
            url.push_str("?t=10");
        }
        let response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            Err(format!("Docker API returned {status}: {body}"))
        }
    }
}

pub(super) fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(super) fn join_container_path(parent: &str, name: &str) -> String {
    let parent = parent.trim_end_matches('/');
    if parent.is_empty() {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

pub(super) fn split_container_path(path: &str) -> Result<(&str, &str), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" || !trimmed.starts_with('/') {
        return Err("path must be an absolute file path".to_owned());
    }
    let trimmed = trimmed.trim_end_matches('/');
    let (parent, name) = trimmed
        .rsplit_once('/')
        .ok_or_else(|| "invalid path".to_owned())?;
    let parent = if parent.is_empty() { "/" } else { parent };
    if name.is_empty() || name == "." || name == ".." {
        return Err("invalid file name".to_owned());
    }
    Ok((parent, name))
}

pub(super) fn docker_create_body(config: &DockerContainerConfig) -> Result<Value, String> {
    let mut exposed = Map::new();
    let mut bindings = Map::new();
    for port in config
        .ports
        .iter()
        .map(|port| port.trim())
        .filter(|port| !port.is_empty())
    {
        let parts: Vec<&str> = port.split(':').collect();
        let (host_part, container_part) = match parts.as_slice() {
            [container] => (String::new(), (*container).to_owned()),
            [host, container] => ((*host).to_owned(), (*container).to_owned()),
            [ip, host, container] => (format!("{ip}:{host}"), (*container).to_owned()),
            _ => return Err(format!("invalid port mapping: {port}")),
        };
        let (container_num, proto) = match container_part.split_once('/') {
            Some((num, proto)) => (num, proto),
            None => (container_part.as_str(), "tcp"),
        };
        let container_port: u16 = container_num
            .parse()
            .map_err(|_| format!("invalid container port: {port}"))?;
        let proto = proto.to_lowercase();
        if proto != "tcp" && proto != "udp" {
            return Err(format!("invalid port protocol: {port}"));
        }
        let key = format!("{container_port}/{proto}");
        exposed.entry(key.clone()).or_insert_with(|| json!({}));
        if host_part.is_empty() {
            continue;
        }
        let (host_ip, host_port) = match host_part.rsplit_once(':') {
            Some((ip, host_num)) => (Some(ip.to_owned()), host_num.to_owned()),
            None => (None, host_part.clone()),
        };
        let host_port: u16 = host_port
            .parse()
            .map_err(|_| format!("invalid host port: {port}"))?;
        let mut binding = json!({ "HostPort": host_port.to_string() });
        if let Some(ip) = host_ip.filter(|ip| !ip.is_empty()) {
            binding["HostIp"] = json!(ip);
        }
        bindings
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .expect("port bindings are arrays")
            .push(binding);
    }
    let mut body = json!({
        "Image": config.image,
        "Tty": true,
        "OpenStdin": true,
    });
    let env: Vec<String> = config
        .env
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !env.is_empty() {
        body["Env"] = json!(env);
    }
    let command: Vec<String> = config
        .command
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !command.is_empty() {
        body["Cmd"] = json!(command);
    }
    if !exposed.is_empty() {
        body["ExposedPorts"] = Value::Object(exposed);
    }
    let binds: Vec<String> = config
        .binds
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !binds.is_empty() || !bindings.is_empty() {
        let mut host_config = Map::new();
        if !binds.is_empty() {
            host_config.insert("Binds".to_owned(), json!(binds));
        }
        if !bindings.is_empty() {
            host_config.insert("PortBindings".to_owned(), Value::Object(bindings));
        }
        body["HostConfig"] = Value::Object(host_config);
    }
    Ok(body)
}

pub(super) fn docker_config_from_inspect(value: &Value) -> DockerContainerConfig {
    let image = value["Config"]["Image"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let name = value["Name"]
        .as_str()
        .map(|name| name.trim_start_matches('/').to_owned())
        .filter(|name| !name.is_empty());
    let binds = value["HostConfig"]["Binds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|bind| bind.as_str().map(str::to_owned))
        .collect();
    let env = value["Config"]["Env"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect();
    let command = value["Config"]["Cmd"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect();
    let mut ports = Vec::new();
    if let Some(bindings) = value["HostConfig"]["PortBindings"].as_object() {
        for (container, values) in bindings {
            let container = container.trim_end_matches("/tcp");
            for binding in values.as_array().into_iter().flatten() {
                let host_port = binding["HostPort"].as_str().unwrap_or_default();
                let host_ip = binding["HostIp"].as_str().unwrap_or_default();
                if host_port.is_empty() {
                    continue;
                }
                if host_ip.is_empty() {
                    ports.push(format!("{host_port}:{container}"));
                } else {
                    ports.push(format!("{host_ip}:{host_port}:{container}"));
                }
            }
        }
    }
    DockerContainerConfig {
        image,
        name,
        binds,
        ports,
        env,
        command,
    }
}

pub(super) fn host_file_list(path: &str) -> Result<Vec<FileEntry>, String> {
    let dir = PathBuf::from(path);
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&dir).map_err(|err| err.to_string())? {
        let item = item.map_err(|err| err.to_string())?;
        let name = item.file_name().to_string_lossy().into_owned();
        let entry_path = item.path().to_string_lossy().into_owned();
        let metadata = match item.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        entries.push(FileEntry {
            name,
            path: entry_path,
            is_dir: metadata.is_dir(),
            size: if metadata.is_dir() { 0 } else { metadata.len() },
            modified,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub(super) fn copy_path(from: &Path, to: &Path) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(from).map_err(|err| err.to_string())?;
    if metadata.is_dir() {
        std::fs::create_dir_all(to).map_err(|err| err.to_string())?;
        for entry in std::fs::read_dir(from).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            copy_path(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::copy(from, to).map_err(|err| err.to_string())?;
    }
    Ok(())
}

pub(super) fn parse_docker_images(value: &Value) -> Vec<DockerImage> {
    let mut images: Vec<DockerImage> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["Id"].as_str()?.to_owned();
            let tags = item["RepoTags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tag| tag.as_str())
                .filter(|tag| !tag.is_empty() && *tag != "<none>:<none>")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            Some(DockerImage {
                id,
                tags,
                size_bytes: item["Size"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    images.sort_by(|a, b| {
        let a_name = a.tags.first().map(String::as_str).unwrap_or(&a.id);
        let b_name = b.tags.first().map(String::as_str).unwrap_or(&b.id);
        a_name.to_lowercase().cmp(&b_name.to_lowercase())
    });
    images
}

/// Decode Docker's log stream. Containers with a TTY return raw bytes; regular
/// containers use 8-byte multiplex frames (stream type, zero padding, BE len).
pub(super) fn parse_docker_logs(bytes: &[u8]) -> String {
    const MAX_LOG_BYTES: usize = 256 * 1024;

    let mut output = Vec::new();
    let mut offset = 0usize;
    let looks_multiplexed =
        bytes.len() >= 8 && bytes[0] <= 2 && bytes[1] == 0 && bytes[2] == 0 && bytes[3] == 0;
    if looks_multiplexed {
        let mut parsed_any = false;
        while offset + 8 <= bytes.len() {
            let stream = bytes[offset];
            if stream > 2
                || bytes[offset + 1] != 0
                || bytes[offset + 2] != 0
                || bytes[offset + 3] != 0
            {
                output.clear();
                break;
            }
            let len = u32::from_be_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let start = offset + 8;
            let Some(end) = start.checked_add(len).filter(|end| *end <= bytes.len()) else {
                output.clear();
                break;
            };
            output.extend_from_slice(&bytes[start..end]);
            offset = end;
            parsed_any = true;
        }
        if !parsed_any {
            output.clear();
        }
    }
    if output.is_empty() && !(looks_multiplexed && offset == bytes.len() && offset > 0) {
        output.extend_from_slice(bytes);
    } else if offset < bytes.len() {
        // Preserve any trailing partial frame/raw bytes rather than dropping output.
        output.extend_from_slice(&bytes[offset..]);
    }
    if output.len() > MAX_LOG_BYTES {
        output = output.split_off(output.len() - MAX_LOG_BYTES);
    }
    String::from_utf8_lossy(&output).into_owned()
}

pub(super) fn apply_docker_stats(resource: &mut VirtualResource, stats: &Value) {
    let cpu_total = stats["cpu_stats"]["cpu_usage"]["total_usage"].as_u64();
    let cpu_prev = stats["precpu_stats"]["cpu_usage"]["total_usage"].as_u64();
    let system_total = stats["cpu_stats"]["system_cpu_usage"].as_u64();
    let system_prev = stats["precpu_stats"]["system_cpu_usage"].as_u64();
    if let (Some(cpu_total), Some(cpu_prev), Some(system_total), Some(system_prev)) =
        (cpu_total, cpu_prev, system_total, system_prev)
    {
        let cpu_delta = cpu_total.saturating_sub(cpu_prev) as f64;
        let system_delta = system_total.saturating_sub(system_prev) as f64;
        if cpu_delta > 0.0 && system_delta > 0.0 && cpu_prev > 0 {
            let online = stats["cpu_stats"]["online_cpus"]
                .as_u64()
                .filter(|value| *value > 0)
                .or_else(|| {
                    stats["cpu_stats"]["cpu_usage"]["percpu_usage"]
                        .as_array()
                        .map(|cpus| cpus.len() as u64)
                })
                .unwrap_or(1) as f64;
            resource.cpu_percent = Some(((cpu_delta / system_delta) * online * 100.0) as f32);
        }
    }

    if let (Some(usage), Some(limit)) = (
        stats["memory_stats"]["usage"].as_u64(),
        stats["memory_stats"]["limit"].as_u64(),
    ) {
        // Docker's memory usage includes page cache; keep it simple and report usage directly.
        resource.memory_used_bytes = Some(usage);
        if limit > 0 {
            resource.memory_total_bytes = Some(limit);
        }
    }
}

pub(super) fn parse_docker_ports(inspect: &Value) -> Vec<ResourcePort> {
    let bindings = inspect["NetworkSettings"]["Ports"]
        .as_object()
        .or_else(|| inspect["HostConfig"]["PortBindings"].as_object());
    let Some(bindings) = bindings else {
        return Vec::new();
    };
    let mut ports = Vec::new();
    for (container_key, values) in bindings {
        let (container_raw, protocol) = container_key
            .split_once('/')
            .unwrap_or((container_key.as_str(), "tcp"));
        let Ok(container_port) = container_raw.parse::<u16>() else {
            continue;
        };
        for binding in values.as_array().into_iter().flatten() {
            let host_port = binding["HostPort"]
                .as_str()
                .and_then(|port| port.parse::<u16>().ok());
            let Some(host_port) = host_port.filter(|port| *port > 0) else {
                continue;
            };
            let host_ip = binding["HostIp"]
                .as_str()
                .map(str::trim)
                .filter(|ip| !ip.is_empty())
                .map(str::to_owned);
            ports.push(ResourcePort {
                host_ip,
                host_port,
                container_port,
                protocol: protocol.to_owned(),
            });
        }
    }
    ports.sort_by(|a, b| {
        a.host_port
            .cmp(&b.host_port)
            .then_with(|| a.container_port.cmp(&b.container_port))
            .then_with(|| a.protocol.cmp(&b.protocol))
            .then_with(|| a.host_ip.cmp(&b.host_ip))
    });
    ports.dedup();
    ports
}

pub(super) fn apply_docker_inspect(resource: &mut VirtualResource, inspect: &Value) {
    resource.ports = parse_docker_ports(inspect);
    if let Some(size) = inspect["SizeRw"].as_u64() {
        resource.disk_used_bytes = Some(size);
    }
    if let Some(size) = inspect["SizeRootFs"].as_u64() {
        resource.disk_total_bytes = Some(size);
    }
    if let Some(started) = inspect["State"]["StartedAt"].as_str() {
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(started) {
            let age = chrono::Utc::now().signed_duration_since(parsed.with_timezone(&chrono::Utc));
            if age.num_seconds() >= 0 {
                resource.uptime_seconds = Some(age.num_seconds() as u64);
            }
        }
    }
}

pub(super) fn docker_endpoints() -> Vec<String> {
    let mut endpoints = Vec::new();
    let mut push = |value: String| {
        let value = value.trim().trim_end_matches('/').to_owned();
        if !value.is_empty() && !endpoints.contains(&value) {
            endpoints.push(value);
        }
    };
    if let Ok(host) = std::env::var("DOCKER_HOST") {
        push(host);
    }

    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        homes.push(home);
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        homes.push(home);
    }
    #[cfg(unix)]
    {
        // A system-mode agent runs as root, so Docker Desktop/Colima/OrbStack
        // sockets owned by the desktop users live outside root's HOME.
        for base in ["/Users", "/home"] {
            if let Ok(entries) = std::fs::read_dir(base) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        homes.push(entry.path());
                    }
                }
            }
        }
    }
    for home in homes {
        for relative in [
            ".docker/run/docker.sock",
            ".docker/desktop/docker.sock",
            ".colima/default/docker.sock",
            ".colima/docker.sock",
            ".orbstack/run/docker.sock",
            ".rd/docker.sock",
        ] {
            let path = home.join(relative);
            if path.exists() {
                push(format!("unix://{}", path.display()));
            }
        }
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = PathBuf::from(runtime).join("docker.sock");
        if path.exists() {
            push(format!("unix://{}", path.display()));
        }
    }
    push("unix:///var/run/docker.sock".to_owned());
    push("unix:///run/docker.sock".to_owned());
    endpoints
}
