import { Fragment, type ReactNode, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';

// The app drawn in HTML after its real window. Titles, sites, sizes and speeds are made up, and it runs faster than real life.
const LINK = 'https://videos.example/watch?v=a1b2c3';
const TITLE = 'Harbour walk, part 1';
const SIZE_MB = 184;
const SPEED_MB = 6.2;

const steps = ['Copy a link', 'Add it', 'Pick a preset', 'It downloads', 'A named file'];

const icons = {
  download: 'M12 15V3M7 10l5 5 5-5M5 21h14',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01',
  gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M19.1 4.9 17 7M7 17l-2.1 2.1',
  chevron: 'm6 9 6 6 6-6',
  check: 'M20 6 9 17l-5-5',
  link: 'M10 13a5 5 0 0 0 7 0l3-3a5 5 0 0 0-7-7l-1 1M14 11a5 5 0 0 0-7 0l-3 3a5 5 0 0 0 7 7l1-1',
  info: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20M12 16v-4M12 8h.01',
  pause: 'M9 5v14M15 5v14',
};

function Icon({ name }: { name: keyof typeof icons }) {
  return (
    <svg className="sc-icon" viewBox="0 0 24 24">
      <path d={icons[name]} />
    </svg>
  );
}

type Download = { no: string; title: string; site: string; format: string; size: number; percent?: number };

const history: Download[] = [
  { no: '0127', title: 'Night radio, episode 4', site: 'audio.example', format: 'mp3', size: 48.2 },
  { no: '0126', title: 'Allotment in March', site: 'videos.example', format: '720p mp4', size: 212 },
];

/** One line of the list; without `percent` it is done. */
function Row({ no, title, site, format, size, percent }: Download) {
  const running = percent !== undefined;

  return (
    <div className="sc-row">
      <span className="sc-no">{no}</span>
      <span>
        {title}
        <span className="sc-site">{site}</span>
      </span>
      <span className="sc-cell">{format}</span>
      <span className="sc-cell sc-num">{size.toFixed(1)} MB</span>
      <span className="sc-cell sc-num">{running && `${SPEED_MB} MB/s`}</span>
      <span className="sc-cell">{running && `0:${String(Math.ceil((size * (100 - percent)) / 100 / SPEED_MB)).padStart(2, '0')}`}</span>
      <span className="sc-state" data-running={running || undefined}>
        {running ? (
          `Downloading ${percent}%`
        ) : (
          <>
            <Icon name="check" /> Done
          </>
        )}
      </span>
      {running && (
        <span className="sc-rule">
          <i style={{ transform: `scaleX(${percent / 100})` }} />
        </span>
      )}
    </div>
  );
}

function Head({ label, count, columns }: { label: string; count: number; columns: boolean }) {
  return (
    <div className="sc-row sc-head">
      <span>
        {label} {count}
      </span>
      {columns && (
        <>
          <span className="sc-cell">Format</span>
          <span className="sc-cell sc-num">Size</span>
          <span className="sc-cell sc-num">Speed</span>
          <span className="sc-cell">ETA</span>
          <span className="sc-state">Status</span>
        </>
      )}
    </div>
  );
}

type AppProps = {
  /** The clipboard offer under the link field. */
  offer?: boolean;
  /** The pasted link is in the field; `reading` is how far the page is read, then the preset card shows. */
  link?: { reading?: number };
  /** The new download: its percent, or done. */
  job?: number | 'done';
  toast?: string;
  file?: boolean;
};

function App({ offer, link, job, toast, file }: AppProps) {
  const running = typeof job === 'number';
  const added: Download = { no: '0128', title: TITLE, site: 'videos.example', format: 'best mp4', size: SIZE_MB };
  const done = job === 'done' ? [added, ...history] : history;

  return (
    <>
      <div className="sc-title">
        <Icon name="download" /> ytdlpd
        <span className="sc-window">
          <span>–</span>
          <span>□</span>
          <span>×</span>
        </span>
      </div>
      <div className="sc-body">
        <div className="sc-side">
          <div className="sc-nav" data-on>
            <Icon name="download" />
            <span>Downloads</span>
            <span className="sc-count">{running && 1}</span>
          </div>
          <div className="sc-nav">
            <Icon name="list" />
            <span>Logs</span>
          </div>
          <div className="sc-nav">
            <Icon name="gear" />
            <span>Settings</span>
          </div>
          <div className="sc-tools">
            {['yt-dlp', 'ffmpeg', 'ffprobe', 'JavaScript'].map((tool) => (
              <div key={tool}>
                {tool}
                <Icon name="check" />
              </div>
            ))}
          </div>
        </div>
        <div className="sc-main">
          <div className="sc-intake">
            <div className="sc-field" data-on={link ? true : undefined}>
              <Icon name="link" />
              {link ? LINK : 'Paste links, one per line'}
            </div>
            <div className="sc-btn" data-primary={link ? true : undefined}>
              <Icon name="download" />
              <span className="sc-wide">Download</span>
            </div>
          </div>
          {offer && (
            <div className="sc-offer">
              <Icon name="info" />
              <span>Link on your clipboard: videos.example/watch?v=a1b2c3</span>
              <span className="sc-btn" data-primary data-target="add">
                Add
              </span>
              <span className="sc-btn">Not now</span>
            </div>
          )}
          {link?.reading !== undefined && (
            <div className="sc-card">
              <div className="sc-reading">
                Reading the page
                <span className="sc-sweep">
                  <i style={{ transform: `translateX(${link.reading * 233}%)` }} />
                </span>
              </div>
            </div>
          )}
          {link && link.reading === undefined && (
            <div className="sc-card">
              <div className="sc-thumb" />
              <div className="sc-info">
                <div className="sc-name">{TITLE}</div>
                <div className="sc-channel">Example channel, 12:04</div>
                <div className="sc-actions">
                  <span className="sc-btn" data-on>
                    Video
                  </span>
                  <span className="sc-btn">Audio</span>
                  <span className="sc-btn">
                    Best <Icon name="chevron" />
                  </span>
                  <span className="sc-btn sc-wide">Choose formats</span>
                  <span className="sc-btn sc-go" data-primary data-target="download">
                    Download
                  </span>
                </div>
              </div>
            </div>
          )}
          <div className="sc-chips">
            <span data-on>All {done.length + (running ? 1 : 0)}</span>
            <span>Active {running ? 1 : 0}</span>
            <span>Done {done.length}</span>
            <span>Failed 0</span>
            <span className="sc-search">Search, or type:audio size:&gt;50mb</span>
          </div>
          <div className="sc-list">
            {running && (
              <>
                <Head label="In progress" count={1} columns />
                <Row {...added} percent={job} />
              </>
            )}
            <Head label="History" count={done.length} columns={!running} />
            {done.map((d) => (
              <Row key={d.no} {...d} />
            ))}
          </div>
          {toast && <div className="sc-toast">{toast}</div>}
          {file && (
            <div className="sc-toast">
              <small>In your downloads folder</small>
              <span className="sc-file">{TITLE} [a1b2c3].mp4</span>
            </div>
          )}
          <div className="sc-status">
            <span>{running ? 1 : 0} running, 0 paused</span>
            <span className="sc-wide">
              <Icon name="pause" /> Pause all
            </span>
            {job === 'done' && !file && <span>Finished: {TITLE}</span>}
            <span>120 GB free on C:</span>
          </div>
        </div>
      </div>
    </>
  );
}

function Browser({ selected, copied }: { selected?: boolean; copied?: boolean }) {
  return (
    <>
      <div className="sc-tabs">
        <span>{TITLE} - videos.example</span>
      </div>
      <div className="sc-address" data-target="address">
        {selected ? <mark>{LINK}</mark> : LINK}
      </div>
      <div className="sc-video">
        <span className="sc-seek" />
      </div>
      <div className="sc-caption">{TITLE}</div>
      {copied && <div className="sc-toast">Link copied</div>}
    </>
  );
}

type Phase = { step: number; ms: number; target?: string; view: (done: number) => ReactNode };

// `target` is what the pointer moves to; `view` gets how much of the phase is done, 0 to 1.
const phases: Phase[] = [
  { step: 0, ms: 1000, view: () => <Browser /> },
  { step: 0, ms: 1250, target: 'address', view: (done) => <Browser selected={done > 0.3} copied={done > 0.6} /> },
  { step: 1, ms: 2000, target: 'add', view: () => <App offer /> },
  { step: 1, ms: 1000, view: (done) => <App link={{ reading: done }} /> },
  { step: 2, ms: 2000, target: 'download', view: () => <App link={{}} /> },
  {
    step: 3,
    ms: 3750,
    view: (done) => <App job={Math.min(99, Math.floor(done * 100))} toast={done < 0.3 ? 'Added to your downloads' : undefined} />,
  },
  { step: 4, ms: 1000, view: () => <App job="done" /> },
  { step: 4, ms: 2500, view: () => <App job="done" file /> },
];

/** Four frames a second, like the app's own progress; CSS glides the bars from one to the next. */
const TICK = 250;
export const LENGTH = phases.reduce((sum, phase) => sum + phase.ms, 0);

const startOf = (index: number) => phases.slice(0, index).reduce((sum, phase) => sum + phase.ms, 0);
const timeline = phases.map((phase, index) => ({ phase, start: startOf(index) }));
const spans = steps.map((_, step) => {
  const own = timeline.filter(({ phase }) => phase.step === step);
  const last = own[own.length - 1]!;
  return { start: own[0]!.start, end: last.start + last.phase.ms };
});

/** The picture at `time` ms. Shares are those of the next tick, so a bar is full when its part ends. */
export function frameAt(time: number) {
  const { phase, start } = timeline.findLast((entry) => entry.start <= time)!;
  const span = spans[phase.step]!;
  return {
    phase,
    step: phase.step,
    done: Math.min(1, (time + TICK - span.start) / (span.end - span.start)),
    view: phase.view(Math.min(1, (time + TICK - start) / phase.ms)),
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

/** A copied link becomes a row, then a file: loops while in view. With reduced motion it rests on the finished frame. */
export function HeroScene() {
  const reduced = useReducedMotion();
  const [playing, setPlaying] = useState(true);
  // null until it plays or a step is chosen
  const [time, setTime] = useState<number | null>(null);
  const design = useRef<HTMLDivElement>(null);
  const pointer = useRef<SVGSVGElement>(null);
  const { phase, step, done, view } = frameAt(time ?? (reduced ? LENGTH - 1 : 0));
  const part = phases.indexOf(phase);

  useEffect(() => {
    if (!playing || reduced) return;
    let inView = false;
    const observer = new IntersectionObserver((entries) => (inView = entries[entries.length - 1]!.isIntersecting), { threshold: 0.3 });
    observer.observe(design.current!.parentElement!);
    const timer = setInterval(() => {
      if (inView && !document.hidden) setTime((now) => ((now ?? 0) + TICK) % LENGTH);
    }, TICK);
    return () => {
      observer.disconnect();
      clearInterval(timer);
    };
  }, [playing, reduced]);

  useLayoutEffect(() => {
    const target = phase.target && !reduced ? design.current!.querySelector(`[data-target="${phase.target}"]`) : null;
    pointer.current!.style.opacity = target ? '1' : '0';
    if (!target) return;
    const from = design.current!.getBoundingClientRect();
    const to = target.getBoundingClientRect();
    const scale = from.width / design.current!.offsetWidth;
    pointer.current!.style.transform = `translate(${(to.left - from.left + to.width * 0.6) / scale}px, ${(to.top - from.top + to.height * 0.6) / scale}px)`;
  }, [phase, reduced]);

  return (
    <div className="sc">
      <p className="sr-only">
        Animation: a video link is copied in a browser. ytdlpd offers it under the link field, you press Add, it reads the page, you
        press Download, the line fills, and the file {TITLE} [a1b2c3].mp4 is in your downloads folder.
      </p>
      <div className="sc-stage" aria-hidden>
        <div className="sc-design" ref={design}>
          {/* A part gets its own DOM: the browser counts moved elements as layout shift, new ones not. */}
          <Fragment key={part}>{view}</Fragment>
          <svg className="sc-pointer" ref={pointer} viewBox="0 0 24 24">
            <path d="M4 2v17l4.5-4.2 3 6.7 2.6-1.2-3-6.6H18z" />
          </svg>
        </div>
      </div>
      <ol className="sc-steps">
        {steps.map((label, index) => (
          <li key={label}>
            <button
              type="button"
              aria-current={index === step ? 'step' : undefined}
              onClick={() => setTime(playing && !reduced ? spans[index]!.start : spans[index]!.end - 1)}
            >
              <span className="cn">{String(index + 1).padStart(4, '0')}</span> {label}
            </button>
            {index === step && <i style={{ transform: `scaleX(${reduced ? 1 : done})` }} />}
          </li>
        ))}
      </ol>
      {!reduced && (
        <button type="button" className="sc-toggle" onClick={() => setPlaying(!playing)}>
          {playing ? 'Pause' : 'Play'}
        </button>
      )}
    </div>
  );
}
