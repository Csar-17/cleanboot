//! Inspección y cambio de estado de tareas programadas sin depender del idioma de Windows.

use std::process::Command;

use crate::{
    model::{BinaryStatus, RiskLevel, TaskItem},
    paths::VersionCache,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskOpError {
    AccessDenied(String),
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTask {
    pub task_path: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    pub hidden: bool,
    pub user_id: Option<String>,
    pub run_level: Option<String>,
    pub triggers: Vec<String>,
    pub command: String,
    pub arguments: String,
    pub com_clsid: Option<String>,
}

/// Decodifica la salida binaria de `schtasks /query /xml ONE` soportando UTF-8, BOM y UTF-16 LE/BE.
pub fn decode_schtasks_output(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    let clean = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(clean).into_owned()
}

/// Parsea el XML de `schtasks /query /xml ONE` sin dependencias externas ni columnas traducidas.
pub fn parse_schtasks_xml(xml: &str) -> Vec<ParsedTask> {
    let mut tasks = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut last_comment_uri: Option<String> = None;
    let mut current: Option<TaskBuilder> = None;
    let mut pos = 0usize;
    let bytes = xml.as_bytes();

    while pos < bytes.len() {
        let Some(rel_lt) = xml[pos..].find('<') else {
            break;
        };
        let text = &xml[pos..pos + rel_lt];
        if let Some(builder) = &mut current
            && !text.trim().is_empty()
        {
            builder.push_text(&stack, &unescape_xml(text.trim()));
        }
        pos += rel_lt;

        if xml[pos..].starts_with("<!--") {
            let after = pos + 4;
            let end = xml[after..].find("-->").map_or(bytes.len(), |i| after + i);
            let comment = xml[after..end].trim();
            if comment.starts_with('\\') {
                last_comment_uri = Some(comment.to_owned());
            }
            pos = if end < bytes.len() {
                end + 3
            } else {
                bytes.len()
            };
            continue;
        }

        if xml[pos..].starts_with("<![CDATA[") {
            let after = pos + 9;
            let end = xml[after..].find("]]>").map_or(bytes.len(), |i| after + i);
            let cdata = xml[after..end].trim();
            if let Some(builder) = &mut current
                && !cdata.is_empty()
            {
                builder.push_text(&stack, cdata);
            }
            pos = if end < bytes.len() {
                end + 3
            } else {
                bytes.len()
            };
            continue;
        }

        if xml[pos..].starts_with("<?") {
            let after = pos + 2;
            let end = xml[after..].find("?>").map_or(bytes.len(), |i| after + i);
            pos = if end < bytes.len() {
                end + 2
            } else {
                bytes.len()
            };
            continue;
        }

        let Some(tag_end_rel) = find_tag_end(&xml[pos..]) else {
            break;
        };
        let raw_tag = &xml[pos + 1..pos + tag_end_rel];
        pos += tag_end_rel + 1;

        let trimmed_tag = raw_tag.trim();
        if trimmed_tag.is_empty() {
            continue;
        }
        if let Some(closing) = trimmed_tag.strip_prefix('/') {
            let name = closing.trim();
            if name.eq_ignore_ascii_case("Task")
                && let Some(builder) = current.take()
                && let Some(task) = builder.finish()
            {
                tasks.push(task);
            }
            if let Some(idx) = stack.iter().rposition(|t| t.eq_ignore_ascii_case(name)) {
                stack.truncate(idx);
            }
            continue;
        }

        let self_closing = trimmed_tag.ends_with('/');
        let tag_body = trimmed_tag.strip_suffix('/').unwrap_or(trimmed_tag).trim();
        let tag_name = tag_body
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("");
        if tag_name.is_empty() {
            continue;
        }

        if tag_name.eq_ignore_ascii_case("Task") {
            current = Some(TaskBuilder::new(last_comment_uri.take()));
        } else if let Some(builder) = &mut current {
            builder.on_open_tag(&stack, tag_name);
        }

        if !self_closing {
            stack.push(tag_name.to_owned());
        } else if tag_name.eq_ignore_ascii_case("Task") {
            current = None;
        }
    }

    tasks
}

fn find_tag_end(slice: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in slice.bytes().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(idx);
        }
    }
    None
}

#[derive(Default)]
struct TaskBuilder {
    comment_uri: Option<String>,
    uri: Option<String>,
    author: Option<String>,
    description: Option<String>,
    enabled: Option<bool>,
    hidden: bool,
    user_id: Option<String>,
    run_level: Option<String>,
    triggers: Vec<String>,
    command: String,
    arguments: String,
    com_clsid: Option<String>,
}

impl TaskBuilder {
    fn new(comment_uri: Option<String>) -> Self {
        Self {
            comment_uri,
            ..Default::default()
        }
    }

    fn on_open_tag(&mut self, stack: &[String], tag_name: &str) {
        if stack
            .last()
            .is_some_and(|p| p.eq_ignore_ascii_case("Triggers"))
        {
            let label = friendly_trigger_name(tag_name);
            if !self.triggers.iter().any(|t| t == &label) {
                self.triggers.push(label);
            }
        }
    }

    fn push_text(&mut self, stack: &[String], text: &str) {
        let Some(leaf) = stack.last() else { return };
        let parent = stack
            .len()
            .checked_sub(2)
            .and_then(|i| stack.get(i))
            .map(String::as_str)
            .unwrap_or("");

        if parent.eq_ignore_ascii_case("RegistrationInfo") {
            if leaf.eq_ignore_ascii_case("URI") {
                append_field(&mut self.uri, text);
            } else if leaf.eq_ignore_ascii_case("Author") {
                append_field(&mut self.author, text);
            } else if leaf.eq_ignore_ascii_case("Description") {
                append_field(&mut self.description, text);
            }
        } else if parent.eq_ignore_ascii_case("Settings") {
            if leaf.eq_ignore_ascii_case("Enabled") {
                self.enabled = Some(!text.eq_ignore_ascii_case("false"));
            } else if leaf.eq_ignore_ascii_case("Hidden") {
                self.hidden = text.eq_ignore_ascii_case("true");
            }
        } else if parent.eq_ignore_ascii_case("Principal") {
            if leaf.eq_ignore_ascii_case("UserId") {
                append_field(&mut self.user_id, text);
            } else if leaf.eq_ignore_ascii_case("RunLevel") {
                append_field(&mut self.run_level, text);
            }
        } else if parent.eq_ignore_ascii_case("Exec") {
            if leaf.eq_ignore_ascii_case("Command") {
                if self.command.is_empty() {
                    self.command.push_str(text);
                }
            } else if leaf.eq_ignore_ascii_case("Arguments") && self.arguments.is_empty() {
                self.arguments.push_str(text);
            }
        } else if parent.eq_ignore_ascii_case("ComHandler") && leaf.eq_ignore_ascii_case("ClassId")
        {
            append_field(&mut self.com_clsid, text);
        }
    }

    fn finish(self) -> Option<ParsedTask> {
        let task_path = self.uri.or(self.comment_uri)?;
        if task_path.is_empty() {
            return None;
        }
        Some(ParsedTask {
            task_path,
            author: self.author,
            description: self.description,
            enabled: self.enabled.unwrap_or(true),
            hidden: self.hidden,
            user_id: self.user_id,
            run_level: self.run_level,
            triggers: self.triggers,
            command: self.command,
            arguments: self.arguments,
            com_clsid: self.com_clsid,
        })
    }
}

fn append_field(slot: &mut Option<String>, text: &str) {
    match slot {
        Some(existing) => existing.push_str(text),
        None => *slot = Some(text.to_owned()),
    }
}

fn friendly_trigger_name(tag: &str) -> String {
    match tag {
        "LogonTrigger" => "Inicio de sesión".to_owned(),
        "BootTrigger" => "Arranque".to_owned(),
        "TimeTrigger" => "Hora programada".to_owned(),
        "CalendarTrigger" => "Calendario".to_owned(),
        "IdleTrigger" => "Inactividad".to_owned(),
        "EventTrigger" => "Evento".to_owned(),
        "SessionStateChangeTrigger" => "Cambio de sesión".to_owned(),
        "RegistrationTrigger" => "Al registrar".to_owned(),
        other => other.to_owned(),
    }
}

fn unescape_xml(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if let Some(dec) = entity.strip_prefix('#') => {
                    dec.parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn scan_tasks(cache: &mut VersionCache) -> (Vec<TaskItem>, Option<String>) {
    #[cfg(not(windows))]
    {
        let _ = cache;
        (Vec::new(), Some("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let output = match Command::new("schtasks.exe")
            .args(["/query", "/xml", "ONE"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(out) => out,
            Err(err) => {
                return (
                    Vec::new(),
                    Some(format!("No se pudo ejecutar schtasks.exe: {err}")),
                );
            }
        };

        if !output.status.success() && output.stdout.is_empty() {
            let stderr = decode_schtasks_output(&output.stderr);
            return (
                Vec::new(),
                Some(format!("schtasks /query /xml ONE falló: {}", stderr.trim())),
            );
        }

        let xml = decode_schtasks_output(&output.stdout);
        let parsed = parse_schtasks_xml(&xml);
        let items = parsed
            .into_iter()
            .map(|task| build_task_item(task, cache))
            .collect();
        (items, None)
    }
}

pub fn build_task_item(task: ParsedTask, cache: &mut VersionCache) -> TaskItem {
    let name = task
        .task_path
        .rsplit('\\')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(&task.task_path)
        .to_owned();

    let raw_command = if !task.command.is_empty() {
        if task.arguments.is_empty() {
            task.command.clone()
        } else {
            format!("{} {}", task.command, task.arguments)
        }
    } else if let Some(clsid) = &task.com_clsid {
        format!("COM {clsid}")
    } else {
        String::new()
    };

    let inspected = if !task.command.is_empty() {
        cache.inspect_command(&task.command)
    } else {
        cache.inspect_command(&raw_command)
    };

    let lower_path = task.task_path.to_ascii_lowercase();
    let is_windows_internal = lower_path.starts_with(r"\microsoft\windows\");
    let author_is_ms = task
        .author
        .as_deref()
        .is_some_and(|a| a.to_ascii_lowercase().contains("microsoft"));
    let is_microsoft = is_windows_internal
        || lower_path.starts_with(r"\microsoft\")
        || inspected.is_microsoft
        || author_is_ms;

    let highest = task
        .run_level
        .as_deref()
        .is_some_and(|r| r.eq_ignore_ascii_case("HighestAvailable"));
    let system_principal = task.user_id.as_deref().is_some_and(|u| {
        matches!(
            u.to_ascii_uppercase().as_str(),
            "S-1-5-18" | "S-1-5-19" | "S-1-5-20" | "SYSTEM" | "NT AUTHORITY\\SYSTEM"
        )
    });
    let requires_admin = is_microsoft || highest || system_principal;

    let risk = if is_windows_internal || system_principal {
        RiskLevel::High
    } else if is_microsoft || highest {
        RiskLevel::Medium
    } else {
        RiskLevel::Low
    };

    TaskItem {
        id: format!("task:{}", task.task_path),
        name,
        task_path: task.task_path,
        author: task.author,
        description: task.description,
        triggers: task.triggers,
        raw_command,
        executable_path: inspected.executable_path,
        binary_status: if task.command.is_empty() && task.com_clsid.is_some() {
            BinaryStatus::NotApplicable
        } else {
            inspected.status
        },
        company: inspected.company,
        file_description: inspected.file_description,
        is_microsoft,
        is_windows_internal,
        enabled: task.enabled,
        hidden: task.hidden,
        requires_admin,
        risk,
    }
}

pub fn task_xml_export_args(task_path: &str) -> Vec<String> {
    vec![
        "/query".to_owned(),
        "/tn".to_owned(),
        task_path.to_owned(),
        "/xml".to_owned(),
    ]
}

pub fn task_delete_args(task_path: &str) -> Vec<String> {
    vec![
        "/delete".to_owned(),
        "/tn".to_owned(),
        task_path.to_owned(),
        "/f".to_owned(),
    ]
}

pub fn task_create_from_xml_args(task_path: &str, xml_file: &std::path::Path) -> Vec<String> {
    vec![
        "/create".to_owned(),
        "/tn".to_owned(),
        task_path.to_owned(),
        "/xml".to_owned(),
        xml_file.to_string_lossy().into_owned(),
        "/f".to_owned(),
    ]
}

pub fn export_task_xml(task_path: &str, dest_xml: &std::path::Path) -> Result<(), TaskOpError> {
    #[cfg(not(windows))]
    {
        let _ = (task_path, dest_xml);
        Err(TaskOpError::Other("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let args = task_xml_export_args(task_path);
        let output = Command::new("schtasks.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| {
                TaskOpError::Other(format!("Error al ejecutar schtasks /query: {err}"))
            })?;

        if !output.status.success() || output.stdout.is_empty() {
            let stderr = decode_schtasks_output(&output.stderr);
            let stdout = decode_schtasks_output(&output.stdout);
            let combined = format!("{stderr} {stdout}").trim().to_owned();
            let lower = combined.to_ascii_lowercase();
            if lower.contains("acceso denegado") || lower.contains("access is denied") {
                return Err(TaskOpError::AccessDenied(format!(
                    "Acceso denegado al exportar XML de la tarea {task_path}."
                )));
            }
            return Err(TaskOpError::Other(if combined.is_empty() {
                format!("No se pudo exportar XML de la tarea {task_path}.")
            } else {
                combined
            }));
        }

        let xml = decode_schtasks_output(&output.stdout);
        if !xml.contains("<Task") {
            return Err(TaskOpError::Other(format!(
                "La exportación XML de {task_path} no contiene un nodo <Task> válido."
            )));
        }

        if let Some(parent) = dest_xml.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                TaskOpError::Other(format!("No se pudo crear carpeta de respaldos: {err}"))
            })?;
        }
        std::fs::write(dest_xml, xml.as_bytes()).map_err(|err| {
            TaskOpError::Other(format!(
                "No se pudo guardar respaldo XML en {}: {err}",
                dest_xml.display()
            ))
        })?;
        Ok(())
    }
}

pub fn delete_task(task_path: &str) -> Result<(), TaskOpError> {
    #[cfg(not(windows))]
    {
        let _ = task_path;
        Err(TaskOpError::Other("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let args = task_delete_args(task_path);
        let output = Command::new("schtasks.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| {
                TaskOpError::Other(format!("Error al ejecutar schtasks /delete: {err}"))
            })?;

        if output.status.success() {
            return Ok(());
        }
        let stderr = decode_schtasks_output(&output.stderr);
        let stdout = decode_schtasks_output(&output.stdout);
        let combined = format!("{stderr} {stdout}").trim().to_owned();
        let lower = combined.to_ascii_lowercase();
        if lower.contains("acceso denegado") || lower.contains("access is denied") {
            return Err(TaskOpError::AccessDenied(format!(
                "Acceso denegado al eliminar la tarea {task_path}. Reinicia CleanBoot como administrador."
            )));
        }
        Err(TaskOpError::Other(if combined.is_empty() {
            format!("schtasks /delete devolvió error para {task_path}.")
        } else {
            combined
        }))
    }
}

pub fn restore_task_from_xml(
    task_path: &str,
    xml_file: &std::path::Path,
) -> Result<(), TaskOpError> {
    if !xml_file.is_file() {
        return Err(TaskOpError::Other(format!(
            "No existe el archivo XML de respaldo: {}",
            xml_file.display()
        )));
    }

    #[cfg(not(windows))]
    {
        let _ = task_path;
        Err(TaskOpError::Other("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let args = task_create_from_xml_args(task_path, xml_file);
        let output = Command::new("schtasks.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| {
                TaskOpError::Other(format!("Error al ejecutar schtasks /create: {err}"))
            })?;

        if output.status.success() {
            return Ok(());
        }
        let stderr = decode_schtasks_output(&output.stderr);
        let stdout = decode_schtasks_output(&output.stdout);
        let combined = format!("{stderr} {stdout}").trim().to_owned();
        let lower = combined.to_ascii_lowercase();
        if lower.contains("acceso denegado") || lower.contains("access is denied") {
            return Err(TaskOpError::AccessDenied(format!(
                "Acceso denegado al restaurar la tarea {task_path}. Reinicia CleanBoot como administrador."
            )));
        }
        Err(TaskOpError::Other(if combined.is_empty() {
            format!("schtasks /create devolvió error para {task_path}.")
        } else {
            combined
        }))
    }
}

pub fn set_task_enabled(task_path: &str, enable: bool) -> Result<(), TaskOpError> {
    #[cfg(not(windows))]
    {
        let _ = (task_path, enable);
        Err(TaskOpError::Other("Solo disponible en Windows.".to_owned()))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let flag = if enable { "/enable" } else { "/disable" };
        let output = Command::new("schtasks.exe")
            .args(["/change", "/tn", task_path, flag])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| TaskOpError::Other(format!("Error al ejecutar schtasks: {err}")))?;

        if output.status.success() {
            return Ok(());
        }
        let stderr = decode_schtasks_output(&output.stderr);
        let stdout = decode_schtasks_output(&output.stdout);
        let combined = format!("{stderr} {stdout}").trim().to_owned();
        let lower = combined.to_ascii_lowercase();
        if lower.contains("acceso denegado") || lower.contains("access is denied") {
            return Err(TaskOpError::AccessDenied(format!(
                "Acceso denegado al modificar la tarea {task_path}. Reinicia CleanBoot como administrador."
            )));
        }
        Err(TaskOpError::Other(if combined.is_empty() {
            format!("schtasks /change devolvió error para {task_path}.")
        } else {
            combined
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unicode_and_windows_internal_tasks_without_localized_headers() {
        let xml = r#"
<Tasks>
<!-- \MiEmpresa\Sincronización Periódica -->
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>MiEmpresa &amp; Co</Author>
    <Description>Tarea de comprobación periódica en español (ñ/ó)</Description>
    <URI>\MiEmpresa\Sincronización Periódica</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <Enabled>true</Enabled>
  </Settings>
  <Triggers>
    <LogonTrigger>
      <Enabled>false</Enabled>
    </LogonTrigger>
    <CalendarTrigger />
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>"C:\Program Files\MiEmpresa\sync.exe"</Command>
      <Arguments>--quiet &amp;fast</Arguments>
    </Exec>
  </Actions>
</Task>

<!-- \Microsoft\Windows\.NET Framework\NGEN -->
<Task version="1.6" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <URI>\Microsoft\Windows\.NET Framework\NGEN</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
    </Principal>
  </Principals>
  <Settings>
    <Enabled>false</Enabled>
    <Hidden>true</Hidden>
  </Settings>
  <Triggers>
    <IdleTrigger />
  </Triggers>
  <Actions Context="Author">
    <ComHandler>
      <ClassId>{613FBA38-A3DF-4AB8-9674-5604984A299A}</ClassId>
      <Data><![CDATA[/RuntimeWide]]></Data>
    </ComHandler>
  </Actions>
</Task>
</Tasks>
"#;

        let parsed = parse_schtasks_xml(xml);
        assert_eq!(parsed.len(), 2);

        let first = &parsed[0];
        assert_eq!(first.task_path, r"\MiEmpresa\Sincronización Periódica");
        assert_eq!(first.author.as_deref(), Some("MiEmpresa & Co"));
        assert!(
            first
                .description
                .as_deref()
                .is_some_and(|d| d.contains("comprobación") && d.contains("(ñ/ó)"))
        );
        // El Enabled=false del trigger NO debe sobrescribir Settings/Enabled=true.
        assert!(first.enabled);
        assert_eq!(first.triggers, vec!["Inicio de sesión", "Calendario"]);
        assert_eq!(first.arguments, "--quiet &fast");

        let mut cache = VersionCache::new();
        let item_first = build_task_item(first.clone(), &mut cache);
        assert!(!item_first.is_windows_internal);
        assert!(!item_first.requires_admin);

        let second = &parsed[1];
        assert!(!second.enabled);
        assert!(second.hidden);
        assert_eq!(
            second.com_clsid.as_deref(),
            Some("{613FBA38-A3DF-4AB8-9674-5604984A299A}")
        );
        let item_second = build_task_item(second.clone(), &mut cache);
        assert!(item_second.is_windows_internal);
        assert!(item_second.is_microsoft);
        assert!(item_second.requires_admin);
        assert_eq!(item_second.binary_status, BinaryStatus::NotApplicable);
    }

    #[test]
    fn falls_back_to_comment_uri_and_decodes_boms() {
        let xml = r#"
<Tasks>
<!-- \Carpeta\Mi Tarea -->
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2">
  <Settings />
  <Triggers><BootTrigger /></Triggers>
  <Actions><Exec><Command>C:\Tools\boot.exe</Command></Exec></Actions>
</Task>
</Tasks>"#;
        let parsed = parse_schtasks_xml(xml);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].task_path, r"\Carpeta\Mi Tarea");
        assert!(parsed[0].enabled);
        assert_eq!(parsed[0].triggers, vec!["Arranque"]);

        let mut utf16 = vec![0xFFu8, 0xFE];
        for code in "Tarea ñó".encode_utf16() {
            utf16.extend_from_slice(&code.to_le_bytes());
        }
        assert_eq!(decode_schtasks_output(&utf16), "Tarea ñó");
    }

    #[test]
    fn builds_schtasks_backup_delete_and_restore_commands() {
        let xml_path = std::path::Path::new(r"C:\Backups\tarea.xml");
        assert_eq!(
            task_xml_export_args(r"\MiApp\Update"),
            vec!["/query", "/tn", r"\MiApp\Update", "/xml"]
        );
        assert_eq!(
            task_delete_args(r"\MiApp\Update"),
            vec!["/delete", "/tn", r"\MiApp\Update", "/f"]
        );
        assert_eq!(
            task_create_from_xml_args(r"\MiApp\Update", xml_path),
            vec![
                "/create",
                "/tn",
                r"\MiApp\Update",
                "/xml",
                r"C:\Backups\tarea.xml",
                "/f"
            ]
        );
    }
}
