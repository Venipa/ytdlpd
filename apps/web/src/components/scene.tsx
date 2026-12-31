import { type ReactNode, type RefObject, useEffect, useState, useSyncExternalStore } from 'react';

// What the animated scenes of the home page share: the loop, its controls, and the desktop's wallpaper.

/** One part of a loop. `view` gets how much of it is done, 0 to 1. */
type Phase = { step: number; ms: number; view: (done: number) => unknown };

/** Four frames a second, like the app's own progress; CSS glides the bars from one to the next. */
const TICK = 250;

/** The parts of a loop laid out in time. */
export function timeline<P extends Phase>(phases: P[]) {
  let end = 0;
  const parts = phases.map((phase) => ({ phase, start: end, end: (end += phase.ms) }));
  const spanOf = (step: number) => {
    const own = parts.filter(({ phase }) => phase.step === step);
    return { start: own[0]!.start, end: own[own.length - 1]!.end };
  };

  return {
    LENGTH: end,
    spanOf,
    /** The picture at `time` ms. Shares are those of the next tick, so a bar is full when its part ends. */
    frameAt(time: number) {
      const { phase, start } = parts.findLast((part) => part.start <= time)!;
      const span = spanOf(phase.step);
      return {
        phase,
        step: phase.step,
        done: Math.min(1, (time + TICK - span.start) / (span.end - span.start)),
        view: phase.view(Math.min(1, (time + TICK - start) / phase.ms)) as ReturnType<P['view']>,
      };
    },
  };
}

const reducedMotion = '(prefers-reduced-motion: reduce)';
function useReducedMotion() {
  return useSyncExternalStore(
    (changed) => {
      const query = matchMedia(reducedMotion);
      query.addEventListener('change', changed);
      return () => query.removeEventListener('change', changed);
    },
    () => matchMedia(reducedMotion).matches,
    () => false,
  );
}

/** The clock of a loop: runs while `stage` is in view. With reduced motion it stands still. */
export function useLoop(length: number, stage: RefObject<HTMLElement | null>) {
  const reduced = useReducedMotion();
  const [wanted, setPlaying] = useState(true);
  // null until it plays or a step is chosen
  const [time, setTime] = useState<number | null>(null);
  const playing = wanted && !reduced;

  useEffect(() => {
    if (!playing) return;
    let inView = false;
    const observer = new IntersectionObserver((entries) => (inView = entries[entries.length - 1]!.isIntersecting), { threshold: 0.3 });
    observer.observe(stage.current!);
    const timer = setInterval(() => {
      if (inView && !document.hidden) setTime((now) => ((now ?? 0) + TICK) % length);
    }, TICK);
    return () => {
      observer.disconnect();
      clearInterval(timer);
    };
  }, [playing, length, stage]);

  return { reduced, playing, setPlaying, time, setTime };
}

/** Where `element` stands in `drawing`. Offsets ignore a slide that still runs. */
export function placeIn(drawing: HTMLElement, element: HTMLElement) {
  let [x, y] = [0, 0];
  for (let at: HTMLElement | null = element; at && at !== drawing; at = at.offsetParent as HTMLElement | null) {
    x += at.offsetLeft;
    y += at.offsetTop;
  }
  return { x, y, width: element.offsetWidth, height: element.offsetHeight };
}

/** The wallpaper. The screen is 0 0 1600 900 of it, and it goes on past every edge. */
export function Hills({ viewBox }: { viewBox: string }) {
  return (
    <svg className="hills" viewBox={viewBox} preserveAspectRatio="xMaxYMin slice">
      <circle cx="1180" cy="210" r="62" />
      <path d="M-2400 420-420 300-160 520 0 470 240 330 430 440 690 250 940 430 1180 320 1600 500 1900 350 4000 520V900H-2400z" />
      <path d="M-2400 560-380 470 0 610 300 480 560 600 860 440 1130 590 1390 500 1600 580 2000 470 4000 610V900H-2400z" />
      <path d="M-2400 700-360 640 0 730 380 620 760 720 1120 610 1600 720 2020 630 4000 740V900H-2400z" />
      <path d="M-2400 800-400 760 0 830 500 740 980 820 1600 760 4000 830V900H-2400z" />
      <path d="M-2400 899H4000V1200H-2400z" />
    </svg>
  );
}

/** The numbered steps; the line under the current one fills. */
export function Steps({ labels, current, done, onPick }: { labels: string[]; current?: number; done: number; onPick: (step: number) => void }) {
  return (
    <ol className="sc-steps">
      {labels.map((label, index) => (
        <li key={label}>
          <button type="button" aria-current={index === current ? 'step' : undefined} onClick={() => onPick(index)}>
            <span className="cn">{String(index + 1).padStart(4, '0')}</span> {label}
          </button>
          {index === current && <i style={{ transform: `scaleX(${done})` }} />}
        </li>
      ))}
    </ol>
  );
}

export function PlayButton({ playing, onClick }: { playing: boolean; onClick: () => void }): ReactNode {
  return (
    <button type="button" className="sc-toggle" onClick={onClick}>
      {playing ? 'Pause' : 'Play'}
    </button>
  );
}
