import { useEffect, useState } from "react";

const COLORS = ["#4f46e5", "#14b8a6", "#f59e0b", "#e11d48", "#22c55e", "#3b82f6", "#a855f7"];

let fire: () => void = () => {};
export function celebrate() {
  fire();
}

export function Confetti() {
  const [burst, setBurst] = useState(0);
  useEffect(() => {
    fire = () => setBurst((b) => b + 1);
  }, []);
  useEffect(() => {
    if (!burst) return;
    const t = setTimeout(() => setBurst(0), 2600);
    return () => clearTimeout(t);
  }, [burst]);
  if (!burst) return null;
  return (
    <div className="pointer-events-none fixed inset-0 z-[90] overflow-hidden" key={burst} data-testid="confetti">
      {Array.from({ length: 90 }).map((_, i) => {
        const left = Math.random() * 100;
        const dx = (Math.random() - 0.5) * 240;
        const delay = Math.random() * 0.5;
        const dur = 1.6 + Math.random() * 0.9;
        const w = 6 + Math.random() * 6;
        return (
          <span
            key={i}
            style={{
              position: "absolute",
              left: `${left}%`,
              top: 0,
              width: w,
              height: w * 0.45,
              background: COLORS[i % COLORS.length],
              borderRadius: 2,
              animation: `confetti-fall ${dur}s cubic-bezier(.2,.6,.4,1) ${delay}s forwards`,
              ["--dx" as string]: `${dx}px`,
              ["--rot" as string]: `${(Math.random() - 0.5) * 900}deg`,
            }}
          />
        );
      })}
    </div>
  );
}
