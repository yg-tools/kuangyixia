//! 输出路由 —— 把四种输出目标（剪贴板 / 贴图 / 文件 / 执行外部命令）统一进一条管线。
//!
//! 静止截图与滚动长截图**共用**这个模块，这是「两套工具合成一个软件」的接缝。

use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTarget {
    Clipboard,
    Pin,
    File(PathBuf),
    /// 保存后串接外部命令（OCR / 上传 / 重命名）。命令里的 `{file}` 会被替换为实际路径。
    Exec { save_to: PathBuf, command: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPlan {
    pub targets: Vec<OutputTarget>,
}

impl OutputPlan {
    pub fn clipboard() -> Self { Self { targets: vec![OutputTarget::Clipboard] } }

    /// 解析 `-o` 参数。多目标用 `;` 分隔。
    /// 语法：`clip` / `pin` / `路径` / `路径;exec(命令)` / `exec(命令)`。
    pub fn parse(spec: &str) -> Result<Self, OutputError> {
        let mut targets = Vec::new();
        let mut pending_file: Option<PathBuf> = None;

        for raw in spec.split(';') {
            let s = raw.trim();
            if s.is_empty() { continue; }
            let lower = s.to_ascii_lowercase();

            if lower == "clip" || lower == "clipboard" {
                targets.push(OutputTarget::Clipboard);
            } else if lower == "pin" {
                targets.push(OutputTarget::Pin);
            } else if lower.starts_with("exec(") && lower.ends_with(')') {
                let command = s[5..s.len() - 1].trim().to_string();
                if command.is_empty() {
                    return Err(OutputError("exec() 里的命令为空".into()));
                }
                let save_to = pending_file.take().unwrap_or_else(default_temp_path);
                targets.push(OutputTarget::Exec { save_to, command });
            } else {
                let p = PathBuf::from(s);
                if let Some(prev) = pending_file.take() {
                    targets.push(OutputTarget::File(prev));
                }
                pending_file = Some(p);
            }
        }
        if let Some(p) = pending_file {
            targets.push(OutputTarget::File(p));
        }
        if targets.is_empty() {
            return Err(OutputError("-o 参数为空".into()));
        }
        Ok(Self { targets })
    }

    /// 把 `{file}` 占位符替换成实际保存路径。
    ///
    /// 注意：这里不做引号包裹，因为模板可能已经自带引号（`"{file}"`）。
    /// 调用方如果没加引号且路径含空格，由 `quote_if_needed` 兜底。
    pub fn expand(template: &str, path: &std::path::Path) -> String {
        let p = path.to_string_lossy();
        // 模板里没给 {file} 加引号时，自动补引号，避免空格截断
        let need_quote = !template.contains("\"{file}\"")
            && !template.contains("'{file}'")
            && p.contains(' ');
        let replacement = if need_quote { format!("\"{p}\"") } else { p.to_string() };
        template.replace("{file}", &replacement)
    }
}

#[derive(Debug, Clone)]
pub struct OutputError(pub String);
impl fmt::Display for OutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "输出参数错误：{}", self.0) }
}
impl std::error::Error for OutputError {}

/// `exec(...)` 没指定保存路径时的默认落点。
/// 用 std::env::temp_dir() 真正解析系统临时目录，不是字面写 "%TEMP%"。
fn default_temp_path() -> PathBuf {
    std::env::temp_dir().join("KYX").join("shot.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_target() {
        assert_eq!(OutputPlan::parse("clip").unwrap(), OutputPlan::clipboard());
        assert_eq!(OutputPlan::parse("pin").unwrap().targets, vec![OutputTarget::Pin]);
        assert_eq!(
            OutputPlan::parse(r"D:\shots\a.png").unwrap().targets,
            vec![OutputTarget::File(PathBuf::from(r"D:\shots\a.png"))]
        );
    }

    #[test]
    fn parses_semicolon_exec_hook() {
        let p = OutputPlan::parse(r"D:\shots\a.png;exec(tesseract {file} stdout)").unwrap();
        assert_eq!(p.targets.len(), 1);
        match &p.targets[0] {
            OutputTarget::Exec { save_to, command } => {
                assert_eq!(save_to, &PathBuf::from(r"D:\shots\a.png"));
                assert_eq!(command, "tesseract {file} stdout");
            }
            other => panic!("应为 Exec，实得 {other:?}"),
        }
    }

    #[test]
    fn exec_without_path_gets_default_temp() {
        let p = OutputPlan::parse("exec(upload {file})").unwrap();
        assert!(matches!(p.targets[0], OutputTarget::Exec { .. }));
    }

    #[test]
    fn multiple_targets() {
        let p = OutputPlan::parse("clip;pin;D:/a.png").unwrap();
        assert_eq!(p.targets.len(), 3);
    }

    #[test]
    fn expand_replaces_placeholder() {
        assert_eq!(
            OutputPlan::expand("ocr {file} --lang chi", std::path::Path::new("C:/s/1.png")),
            "ocr C:/s/1.png --lang chi"
        );
    }

    #[test]
    fn rejects_empty() {
        assert!(OutputPlan::parse("").is_err());
        assert!(OutputPlan::parse("exec()").is_err());
    }
}
