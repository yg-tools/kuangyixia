/** Manual browser regression fixture; excluded from the production entry. */
import { useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Annotator } from "./overlay/Annotator";
import { ipc, type ImageDto } from "./ipc";
import "./styles.css";
const bg = document.createElement("canvas"); bg.width = 1600; bg.height = 1000;
const g = bg.getContext("2d")!;
for (let y = 0; y < 1000; y += 20) for (let x = 0; x < 1600; x += 20) {
  g.fillStyle = ((x + y) / 20) % 2 ? "#e5edf6" : "#fff"; g.fillRect(x, y, 20, 20);
}
g.fillStyle = "#e54332"; g.fillRect(180, 180, 160, 100);
g.fillStyle = "#223344"; g.font = "28px sans-serif"; g.fillText("KYX：调框后标注应留在原位置", 180, 150);
const src = bg.toDataURL();
let fail = false;
const record = async (kind: string, image: ImageDto) => {
  if (fail) throw new Error("模拟输出失败");
  (window as any).kyxResult = { kind, image };
};
ipc.annotationPreferences = async () => true;
ipc.timing = async () => true;
ipc.output = async (_s, image) => { await record("copy", image); return { targets: [], expanded: [] }; };
ipc.saveImage = async image => { await record("save", image); return "fixture.png"; };
ipc.pin = async image => { await record("pin", image); return true; };
function Fixture() {
  const [bounds, setBounds] = useState({ x: 140, y: 120, w: 500, h: 320 });
  const [version, setVersion] = useState(1); const [done, setDone] = useState("");
  const escape = useRef<(() => void) | null>(null);
  (window as any).kyxFixture = { bounds, reset: () => { setDone(""); setVersion(v => v + 1); }, fail: (v: boolean) => { fail = v; } };
  return <><img src={src} style={{ position: "fixed", width: 1600, height: 1000 }} />
    {!done && <Annotator key={version} imageSrc="" frozenSrc={src} scale={1} bounds={bounds} onBounds={setBounds}
      isCurrent={() => true} escapeRef={escape} onComplete={() => setDone("输出完成")} onCancel={() => setDone("已取消")} onScroll={() => {}} />}
    {done && <div style={{ position: "fixed", left: 20, top: 20, padding: 20, background: "white" }}>{done}<button onClick={() => { setDone(""); setVersion(v => v + 1); }}>重新开始</button></div>}
    <button style={{ position: "fixed", left: 20, bottom: 20, zIndex: 30 }} onClick={() => escape.current?.()}>测试 Esc 入口</button>
  </>;
}
createRoot(document.getElementById("root")!).render(<Fixture />);
