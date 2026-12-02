import { useEffect, useState } from "react";
import type { SettingsView } from "../ipc";
import { ToolIcon } from "./ToolIcon";

interface Props {
  settings: SettingsView;
  onClose: () => void;
  onSaveHotkeys: (h: {
    capture: string; scroll: string; pin: string; color: string; quit: string;
  }) => Promise<{ ok: string[]; failed: string[] }>;
  onToggleAutostart: (enabled: boolean) => Promise<boolean>;
  onDismissOnboarding: (done: boolean) => Promise<void>;
  onPickSaveDir: () => Promise<SettingsView | null>;
  onSaveDir: (dir: string | null) => Promise<SettingsView>;
  onOpenSaveDir: () => Promise<boolean>;
  /** 首次启动显示时为 true：多一个「不再显示」勾选 */
  firstRun: boolean;
}

const KEY_FIELDS: Array<{ k: keyof Hotkeys; label: string; hint: string }> = [
  { k: "capture", label: "框选截图", hint: "默认 F1" },
  { k: "scroll", label: "滚动长截图", hint: "默认 F2" },
  { k: "pin", label: "贴图", hint: "默认 F3" },
  { k: "color", label: "取色", hint: "默认 C，F1 悬停或标注时有效" },
  { k: "quit", label: "退出程序", hint: "默认 Ctrl+Alt+Q，必须有" },
];

interface Hotkeys {
  capture: string; scroll: string; pin: string; color: string; quit: string;
}

export function GuidePanel({
  settings, onClose, onSaveHotkeys, onToggleAutostart, onDismissOnboarding,
  onPickSaveDir, onSaveDir, onOpenSaveDir, firstRun,
}: Props) {
  const [hk, setHk] = useState<Hotkeys>({ ...settings.hotkeys });
  const [saveDir, setSaveDir] = useState(settings.save_dir);
  const [autostart, setAutostart] = useState(settings.autostart_actual);
  const [noMore, setNoMore] = useState(false);
  const [msg, setMsg] = useState(settings.hotkey_failed?.length ? "部分快捷键没注册上，见下方" : "");
  const [saveMsg, setSaveMsg] = useState(settings.save_dir_warning ?? "");
  const [saveWarn, setSaveWarn] = useState(!!settings.save_dir_warning);
  const [failed, setFailed] = useState<string[]>(settings.hotkey_failed ?? []);
  const [busy, setBusy] = useState(false);
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    setSaveDir(settings.save_dir);
    setSaveWarn(!!settings.save_dir_warning);
    if (settings.save_dir_warning) setSaveMsg(settings.save_dir_warning);
  }, [settings.save_dir, settings.save_dir_warning]);

  const dirChanged = saveDir.trim() !== settings.save_dir;
  const saveBusy = busy || picking;

  const pickDir = async () => {
    setPicking(true); setSaveMsg(""); setSaveWarn(false);
    try {
      const next = await onPickSaveDir();
      if (next) {
        setSaveDir(next.save_dir);
        setSaveWarn(!!next.save_dir_warning);
        setSaveMsg(next.save_dir_warning ?? "保存位置已更新");
      }
    } catch (e) {
      setSaveWarn(true);
      setSaveMsg(`改保存位置失败：${e}`);
    } finally { setPicking(false); }
  };

  const applyDir = async () => {
    setBusy(true); setSaveMsg(""); setSaveWarn(false);
    try {
      const next = await onSaveDir(saveDir);
      setSaveDir(next.save_dir);
      setSaveWarn(!!next.save_dir_warning);
      setSaveMsg(next.save_dir_warning ?? "保存位置已更新");
    } catch (e) {
      setSaveWarn(true);
      setSaveMsg(`改保存位置失败：${e}`);
    } finally { setBusy(false); }
  };

  const resetDir = async () => {
    setBusy(true); setSaveMsg(""); setSaveWarn(false);
    try {
      const next = await onSaveDir(null);
      setSaveDir(next.save_dir);
      setSaveWarn(false);
      setSaveMsg("已恢复默认保存位置");
    } catch (e) {
      setSaveWarn(true);
      setSaveMsg(`恢复默认失败：${e}`);
    } finally { setBusy(false); }
  };

  const openDir = async () => {
    setSaveMsg(""); setSaveWarn(false);
    try { await onOpenSaveDir(); }
    catch (e) { setSaveWarn(true); setSaveMsg(`打开文件夹失败：${e}`); }
  };

  const saveKeys = async () => {
    setBusy(true); setMsg(""); setFailed([]);
    try {
      const r = await onSaveHotkeys(hk);
      setFailed(r.failed);
      setMsg(r.failed.length ? "部分快捷键被占用，见下方提示" : "快捷键已生效");
    } catch (e) {
      setMsg(`保存失败：${e}`);
    } finally { setBusy(false); }
  };

  const toggleAuto = async () => {
    const next = !autostart;
    setBusy(true);
    try {
      const actual = await onToggleAutostart(next);
      setAutostart(actual);
      setMsg(actual ? "已开启开机自启" : "已关闭开机自启");
    } catch (e) {
      setMsg(`设置失败：${e}`);
    } finally { setBusy(false); }
  };

  const close = async () => {
    if (busy || picking) return;
    if (firstRun && noMore) {
      try { await onDismissOnboarding(true); }
      catch (e) { setMsg(`保存失败：${e}`); return; }
    }
    onClose();
  };

  return (
    <div className="guide-mask" onClick={close}>
      <div className="guide" onClick={(e) => e.stopPropagation()}>
        <div className="guide-head">
          <h2>KYX 使用说明</h2>
          <button className="x" onClick={close} title="关闭" aria-label="关闭"><ToolIcon name="close" size={16} /></button>
        </div>

        <div className="guide-body">
          <section>
            <h3>怎么用</h3>
            <ol className="steps">
              <li>按 <kbd>{settings.hotkeys.capture}</kbd> 出现十字放大镜，可直接按 <kbd>{settings.hotkeys.color}</kbd> 复制色值（<kbd>Shift</kbd> 切 HEX/RGB），或拖拽框选进入标注</li>
              <li>选工具在图上标注，按 <kbd>Enter</kbd> 或 <kbd>Ctrl+C</kbd> 复制；可直接粘贴到微信</li>
              <li>工具条上点识别文字，结果会单独弹出，可改可复制；长图可分段复制</li>
              <li>按 <kbd>{settings.hotkeys.scroll}</kbd> 框选可滚动区域，松开即自己滚动。操作条可点「手动」或「自动」，也可识别文字、标注、复制、保存或取消；再按一次该键会复制</li>
              <li>按 <kbd>{settings.hotkeys.pin}</kbd> 可同时钉多张图在屏幕最上层；贴图窗 <kbd>Ctrl+滚轮</kbd> 调透明度，右键菜单支持识字、复制、保存、鼠标穿透与全部关闭（穿透后从托盘右键恢复）</li>
              <li>程序常驻托盘，不占用窗口；<kbd>Esc</kbd> 随时取消</li>
            </ol>
          </section>

          <section>
            <h3>快捷键</h3>
            {KEY_FIELDS.map((f) => (
              <label className="keyrow" key={f.k}>
                <span className="klabel">{f.label}</span>
                <input
                  className="kinput"
                  value={hk[f.k]}
                  onChange={(e) => setHk({ ...hk, [f.k]: e.target.value })}
                  placeholder="例如 F1 或 Ctrl+Shift+A"
                  spellCheck={false}
                />
                <span className="khint">{f.hint}</span>
              </label>
            ))}
            <button className="primary" onClick={saveKeys} disabled={busy}>
              {busy ? "应用中…" : "保存并立即生效"}
            </button>
            {failed.length > 0 && (
              <ul className="failed">
                {failed.map((f, i) => <li key={i}>{f}</li>)}
              </ul>
            )}
          </section>

          <section>
            <h3>保存位置</h3>
            <div className="saverow">
              <input
                className="kinput saveinput"
                value={saveDir}
                onChange={(e) => setSaveDir(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && dirChanged && !saveBusy) void applyDir(); }}
                placeholder={settings.save_dir_default || "默认保存到系统图片文件夹里的 KYX"}
                aria-label="图片保存文件夹"
                spellCheck={false}
              />
              {dirChanged && (
                <button className="secondary" type="button" onClick={applyDir} disabled={saveBusy}>
                  使用这个地址
                </button>
              )}
              <button className="secondary" type="button" onClick={pickDir} disabled={saveBusy}>
                选择文件夹
              </button>
              <button className="secondary" type="button" onClick={openDir} disabled={saveBusy}>
                打开
              </button>
              {settings.save_dir_custom && (
                <button className="secondary" type="button" onClick={resetDir} disabled={saveBusy}>
                  恢复默认
                </button>
              )}
            </div>
            <p className="note">新保存的截图和长图会放进这里；以前保存的图不动。</p>
            {saveMsg && <p className={`msg${saveWarn ? " warn" : ""}`}>{saveMsg}</p>}
          </section>

          <section>
            <h3>启动</h3>
            <label className="switchrow">
              <input type="checkbox" checked={autostart} onChange={toggleAuto} disabled={busy} />
              <span>开机自动启动</span>
            </label>
            <p className="note">开启后登录 Windows 即自动运行，常驻托盘。</p>
          </section>

          {firstRun && (
            <label className="switchrow">
              <input type="checkbox" checked={noMore} onChange={(e) => setNoMore(e.target.checked)} />
              <span>以后不再显示此说明</span>
            </label>
          )}

          {msg && <p className="msg">{msg}</p>}
        </div>

        <div className="guide-foot">
          <span className="tiny">随时可从托盘右键 → 使用说明 再次打开</span>
          <button className="primary" onClick={close}>开始使用</button>
        </div>
      </div>
    </div>
  );
}
