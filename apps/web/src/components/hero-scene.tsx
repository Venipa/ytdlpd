import { useLayoutEffect, useRef } from 'react';
import { Hills, placeIn, PlayButton, Steps, timeline, useLoop } from './scene';

// A desktop with the browser and the app, drawn in HTML after the real ones. Titles, sites, sizes and speeds are made up, and it
// runs faster than real life.
const TITLE = 'Harbour walk, part 1';
const SIZE_MB = 184;
const SPEED_MB = 6.2;

const steps = ['Point at a video', 'Pick a preset', 'ytdlpd takes it', 'It downloads', 'A named file'];

const icons = {
  download: 'M12 15V3M7 10l5 5 5-5M5 21h14',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01',
  gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M19.1 4.9 17 7M7 17l-2.1 2.1',
  chevron: 'm6 9 6 6 6-6',
  check: 'M20 6 9 17l-5-5',
  link: 'M10 13a5 5 0 0 0 7 0l3-3a5 5 0 0 0-7-7l-1 1M14 11a5 5 0 0 0-7 0l-3 3a5 5 0 0 0 7 7l1-1',
  pause: 'M9 5v14M15 5v14',
  globe: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20M2 12h20M12 2c3 3 4 6.5 4 10s-1 7-4 10c-3-3-4-6.5-4-10s1-7 4-10',
  folder: 'M3 6h6l2 3h10v10H3z',
  file: 'M6 2h8l5 5v15H6zM14 2v5h5',
};

function Icon({ name }: { name: keyof typeof icons }) {
  return (
    <svg className="sc-icon" viewBox="0 0 24 24">
      <path d={icons[name]} />
    </svg>
  );
}

function WindowButtons() {
  return (
    <span className="sc-window">
      <span>–</span>
      <span>□</span>
      <span>×</span>
    </span>
  );
}

type Download = { no: string; title: string; site: string; format: string; size: number; file: string; percent?: number };

const added: Download = { no: '0128', title: TITLE, site: 'videos.example', format: '1080p mp4', size: SIZE_MB, file: `${TITLE} [a1b2c3].mp4` };
const history: Download[] = [
  { no: '0127', title: 'Night radio, episode 4', site: 'audio.example', format: 'mp3', size: 48.2, file: 'Night radio, episode 4 [n4r4d1].mp3' },
  { no: '0126', title: 'Allotment in March', site: 'videos.example', format: '720p mp4', size: 212, file: 'Allotment in March [m4rch7].mp4' },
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

function App({ job, toast }: Pick<View, 'job' | 'toast'>) {
  const running = typeof job === 'number';
  const done = job === 'done' ? [added, ...history] : history;

  return (
    <>
      <div className="sc-title">
        <Icon name="download" /> ytdlpd
        <WindowButtons />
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
            <div className="sc-field">
              <Icon name="link" />
              Paste links, one per line
            </div>
            <div className="sc-btn">
              <Icon name="download" />
              <span className="sc-wide">Download</span>
            </div>
          </div>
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
          <div className="sc-status">
            <span>{running ? 1 : 0} running, 0 paused</span>
            <span className="sc-wide">
              <Icon name="pause" /> Pause all
            </span>
            {job === 'done' && <span className="sc-wide">Finished: {TITLE}</span>}
            <span>120 GB free on C:</span>
          </div>
        </div>
      </div>
    </>
  );
}

const presets = ['Video Best', 'Video 2160p', 'Video 1440p', 'Video 1080p', 'Video 720p', 'Video 480p', 'Audio Best', 'Audio mp3', 'Audio m4a', 'Audio opus'];
const PICKED = 'Video 1080p';

/** The browser extension's bar over the video, with its list. */
function Bar({ bar, picking }: Pick<View, 'bar' | 'picking'>) {
  return (
    <div className="hd-ext" data-added={bar === 'added' || undefined}>
      <span className="hd-ext-main">
        <Icon name={bar === 'added' ? 'check' : 'download'} /> {bar === 'added' ? 'Added' : presets[0]}
      </span>
      {bar !== 'added' && (
        <span className="hd-ext-more" data-target="more">
          <Icon name="chevron" />
        </span>
      )}
      {bar === 'menu' && (
        <div className="hd-ext-menu">
          <small>Download with preset</small>
          {presets.map((preset, index) => (
            <div key={preset} data-target={preset === PICKED ? 'preset' : undefined} data-on={(picking ? preset === PICKED : index === 0) || undefined}>
              <span>{index === 0 && <Icon name="check" />}</span>
              {preset}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Browser({ bar, picking }: Pick<View, 'bar' | 'picking'>) {
  return (
    <>
      <div className="sc-tabs">
        <span>{TITLE} - videos.example</span>
        <WindowButtons />
      </div>
      <div className="sc-address">videos.example/watch?v=a1b2c3</div>
      <div className="sc-video" data-target="video">
        <span className="sc-seek" />
      </div>
      {bar && <Bar bar={bar} picking={picking} />}
      <div className="sc-caption" data-target="caption">
        {TITLE}
      </div>
    </>
  );
}

function Folder() {
  return (
    <>
      <div className="hd-folder-title">
        <Icon name="folder" /> Downloads
        <WindowButtons />
      </div>
      {[added, ...history].map(({ file, size }, index) => (
        <div className="hd-file" key={file} data-new={index === 0 || undefined}>
          <Icon name="file" />
          <span>{file}</span>
          <span>{size.toFixed(1)} MB</span>
        </div>
      ))}
    </>
  );
}

type View = {
  /** The window in use. */
  front: 'browser' | 'app' | 'folder';
  /** The window the picture goes into; none shows the whole desktop. */
  look?: 'browser' | 'app';
  bar?: 'ready' | 'menu' | 'added';
  /** The pointer has reached the preset. */
  picking?: boolean;
  /** The new download: its percent, or done. */
  job?: number | 'done';
  toast?: string;
};

const inBrowser: View = { front: 'browser', look: 'browser' };
const inApp: View = { front: 'app', look: 'app' };
type Phase = { step: number; ms: number; target?: string; view: (done: number) => View };

// `target` is what the pointer moves to; it is only drawn in the browser.
const phases: Phase[] = [
  { step: 0, ms: 1250, target: 'caption', view: () => ({ front: 'browser' }) },
  { step: 0, ms: 1500, target: 'video', view: (done) => ({ ...inBrowser, bar: done > 0.4 ? 'ready' : undefined }) },
  { step: 1, ms: 750, target: 'more', view: () => ({ ...inBrowser, bar: 'ready' }) },
  { step: 1, ms: 1500, target: 'preset', view: (done) => ({ ...inBrowser, bar: 'menu', picking: done > 0.4 }) },
  { step: 2, ms: 750, view: () => ({ ...inBrowser, bar: 'added' }) },
  { step: 2, ms: 1500, view: (done) => ({ ...inApp, job: Math.floor(done * 8), toast: 'Added to your downloads' }) },
  { step: 3, ms: 1750, view: (done) => ({ ...inApp, job: 8 + Math.floor(done * 42) }) },
  { step: 3, ms: 1750, view: (done) => ({ front: 'app', job: 50 + Math.floor(done * 49) }) },
  { step: 4, ms: 1000, view: () => ({ front: 'app', job: 'done' }) },
  { step: 4, ms: 3000, view: () => ({ front: 'folder', look: 'app', job: 'done' }) },
];

export const { LENGTH, frameAt, spanOf } = timeline(phases);

/** The desktop. Everything stands where the styles put it, so the static page is right before any script runs. */
export function Desk({ front, look, bar, picking, job, toast }: View) {
  const frame = (name: View['front']) => ({ className: 'hd-window', 'data-window': name, 'data-front': front === name || undefined });

  return (
    <div className="hd-layer">
      <div className="hd-camera" data-look={look}>
        <Hills viewBox="-800 -300 3200 1500" />
        <div {...frame('browser')}>
          <Browser bar={bar} picking={picking} />
          <svg className="sc-pointer" viewBox="0 0 24 24">
            <path d="M4 2v17l4.5-4.2 3 6.7 2.6-1.2-3-6.6H18z" />
          </svg>
        </div>
        <div {...frame('app')}>
          {/* A list that grows gets its own DOM: the browser counts moved elements as layout shift, new ones not. */}
          <App key={typeof job} job={job} toast={toast} />
        </div>
        <div {...frame('folder')}>
          <Folder />
        </div>
      </div>
    </div>
  );
}

const taskbar = [
  ['browser', 'globe'],
  ['app', 'download'],
  ['folder', 'folder'],
] as const;

/** A video becomes a named file, over the extension's bar and the app: loops while in view. With reduced motion it rests on the file. */
export function HeroScene() {
  const stage = useRef<HTMLDivElement>(null);
  const { reduced, playing, setPlaying, time, setTime } = useLoop(LENGTH, stage);
  const { phase, step, done, view } = frameAt(time ?? (reduced ? LENGTH - 1 : 0));

  useLayoutEffect(() => {
    const browser = stage.current!.querySelector<HTMLElement>('[data-window="browser"]')!;
    const pointer = browser.querySelector<SVGSVGElement>('.sc-pointer')!;
    const target = phase.target && !reduced ? browser.querySelector<HTMLElement>(`[data-target="${phase.target}"]`) : null;
    pointer.style.opacity = target ? '1' : '0';
    if (!target) return;
    const { x, y, width, height } = placeIn(browser, target);
    pointer.style.transform = `translate(${x + width * 0.6}px, ${y + height * 0.55}px)`;
  }, [phase, reduced]);

  return (
    <div className="sc hd">
      <p className="sr-only">
        Animation: on a desktop, the pointer goes over a video in the browser. The ytdlpd button appears above it, its list opens and
        Video 1080p is picked. ytdlpd takes the video, the line fills, and the file {added.file} is in the Downloads folder.
      </p>
      <div className="hd-stage" ref={stage} aria-hidden>
        <Desk {...view} />
        <div className="hd-taskbar">
          <div className="wrap">
            {taskbar.map(([name, icon]) => (
              <span key={name} data-on={view.front === name || undefined}>
                <Icon name={icon} />
              </span>
            ))}
            <time>21:04</time>
          </div>
        </div>
      </div>
      <div className="wrap">
        <Steps
          labels={steps}
          current={step}
          done={reduced ? 1 : done}
          onPick={(index) => setTime(playing ? spanOf(index).start : spanOf(index).end - 1)}
        />
        {!reduced && <PlayButton playing={playing} onClick={() => setPlaying(!playing)} />}
      </div>
    </div>
  );
}
