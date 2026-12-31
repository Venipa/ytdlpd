import { type ComponentProps, type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Hills, placeIn, PlayButton, Steps, timeline, useLoop } from './scene';

// The drop shelf drawn in HTML after the real one, with its measures and words. Titles, sites and sizes are made up.
const LINK = 'videos.example/watch?v=a1b2c3';
const TITLE = 'Lighthouse at dusk';
const DEFAULT = '1080p mp4';
const LATER = 'later';

const steps = ['Drag a link', 'Hold it there', 'Let go on a format', 'It downloads'];

type Row = { name: string; format: string; kind?: string; size: string };
const sections: [string, Row[]][] = [
  [
    'Video',
    [
      { name: 'Best', format: 'Best video', kind: '2160p mp4', size: '2.1 GB' },
      { name: '1080p', format: DEFAULT, kind: 'mp4', size: '414.8 MB' },
      { name: '720p', format: '720p mp4', kind: 'mp4', size: '225.1 MB' },
      { name: '480p', format: '480p mp4', kind: 'mp4', size: '121.1 MB' },
    ],
  ],
  [
    'Audio',
    [
      { name: 'Best', format: 'Best audio', kind: 'opus', size: '22.9 MB' },
      { name: 'mp3', format: 'mp3', size: '33.4 MB' },
      { name: 'm4a', format: 'm4a', size: '21.9 MB' },
    ],
  ],
];

export type View = {
  /** What the shelf shows, also while it slides away. */
  shelf: 'drop' | 'read' | 'ready' | 'done';
  /** The shelf is out of its corner. */
  out: boolean;
  /** The pointer holds the link. */
  held: boolean;
  /** The format under the pointer, or the one that was taken; none is the top, which stands for the default. */
  on?: string;
  percent?: number;
  /** Said under the scene instead of the usual hint. */
  note?: string;
};

/** The link is on its way to the corner. */
export const HELD: View = { shelf: 'drop', out: false, held: true };
/** The link has reached the corner. */
export const OVER: View = { ...HELD, out: true };

/** What happens by itself after `view`, and when. */
export function follows(view: View): { ms: number; view: View } | undefined {
  if (!view.out) return;
  if (view.shelf === 'done') {
    const percent = view.percent! + 3;
    return percent > 16 ? { ms: 300, view: { ...view, out: false } } : { ms: 700, view: { ...view, percent } };
  }
  if (view.shelf === 'drop') return { ms: 250, view: { ...view, shelf: 'read' } };
  if (view.shelf === 'read') return { ms: 1050, view: { ...view, shelf: 'ready' } };
}

/** The link is let go. */
export function dropped(view: View): View {
  if (!view.out) return { ...view, held: false };
  if (view.on === LATER) return { ...view, out: false, held: false, note: 'It waits in the list, not started.' };
  return { shelf: 'done', out: true, held: false, on: view.on ?? DEFAULT, percent: 4 };
}

type Spot = 'link' | 'corner' | 'format';
type Phase = { step: number; ms: number; at?: Spot; view: (done: number) => View };

const done = (part: number): View => ({ ...dropped({ ...OVER, on: '720p mp4' }), percent: Math.round(4 + part * 9) });
// `at` is where the pointer moves to; it stays there when a part has none.
const phases: Phase[] = [
  // the shelf of the round before slides away
  { step: 0, ms: 1000, at: 'link', view: () => ({ ...done(1), out: false }) },
  { step: 0, ms: 750, at: 'corner', view: () => HELD },
  { step: 1, ms: 500, at: 'corner', view: () => OVER },
  { step: 1, ms: 1250, at: 'corner', view: () => ({ ...OVER, shelf: 'read' }) },
  { step: 1, ms: 1000, at: 'corner', view: () => ({ ...OVER, shelf: 'ready' }) },
  { step: 2, ms: 1500, at: 'format', view: () => ({ ...OVER, shelf: 'ready', on: '720p mp4' }) },
  { step: 3, ms: 2750, view: done },
];

export const { LENGTH, frameAt, spanOf } = timeline(phases);
/** The picture without motion: over a format. */
export const REST = spanOf(2).end - 1;

const hints = {
  drop: 'Let go now for your default, or hold.',
  read: 'It reads the page.',
  ready: 'Let go on a format, or at the top for your default.',
  done: 'Taken. Undo takes it back.',
};
function hintFor(view: View | null) {
  if (!view) return 'Take the link yourself: drag it to the corner.';
  if (view.note) return view.note;
  if (view.out) return hints[view.shelf];
  return view.held ? 'Pull it into the marked corner.' : 'Drag the link again, or pick a step.';
}

function Header({ shelf, on, percent }: View) {
  const link = <span className="ds-mono">{LINK}</span>;

  return (
    <div className="ds-head" data-on={(shelf !== 'done' && !on) || undefined}>
      <div className="ds-thumb">
        {shelf === 'drop' && (
          <svg className="sc-icon" viewBox="0 0 24 24">
            <path d="M12 15V3M7 10l5 5 5-5M5 21h14" />
          </svg>
        )}
        {(shelf === 'ready' || shelf === 'done') && <div className="ds-video" />}
      </div>
      <div className="ds-lines">
        {shelf === 'drop' && (
          <>
            <b>Drop to download</b>
            <span>{DEFAULT}, your default</span>
            {link}
          </>
        )}
        {shelf === 'read' && (
          <>
            <b>Reading the page</b>
            <span>Drop now for {DEFAULT}</span>
            {link}
          </>
        )}
        {shelf === 'ready' && (
          <>
            <b>{TITLE}</b>
            <span>Coast films, 24:10</span>
            <span>Drop here for {DEFAULT}</span>
          </>
        )}
        {shelf === 'done' && (
          <>
            <b>{TITLE}</b>
            <span>{on}</span>
            <span className="ds-running">Downloading {percent}%</span>
          </>
        )}
      </div>
      {shelf === 'read' && (
        <div className="ds-rule">
          <i className="ds-sweep" />
        </div>
      )}
      {shelf === 'done' && (
        <div className="ds-rule">
          <i style={{ transform: `scaleX(${percent! / 100})` }} />
        </div>
      )}
    </div>
  );
}

export function Shelf({ view, onUndo }: { view: View; onUndo?: () => void }) {
  const { shelf, on } = view;
  const choices = shelf === 'read' || shelf === 'ready';
  const line = (format: string) => ({ className: 'ds-row', 'data-format': format, 'data-on': (choices && on === format) || undefined });

  return (
    <div className="ds-shelf">
      <Header {...view} />
      <div className="ds-fold" data-open={choices || undefined}>
        <div>
          {sections.map(([name, rows]) => (
            <div className="ds-part" key={name}>
              <em>{name}</em>
              {rows.map((row) => (
                <div {...line(row.format)} key={row.format}>
                  <span>{row.name}</span>
                  <small>
                    {row.kind}
                    {row.format === DEFAULT && <span>Default</span>}
                  </small>
                  <span className="ds-size">{shelf === 'ready' && row.size}</span>
                </div>
              ))}
            </div>
          ))}
          <div className="ds-part">
            <div {...line(LATER)}>Decide later</div>
          </div>
        </div>
      </div>
      <div className="ds-fold" data-open={shelf === 'done' || undefined}>
        <div>
          <div className="ds-foot">
            Goes away by itself in 3 seconds
            <button type="button" tabIndex={-1} onClick={onUndo}>
              Undo
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function Page(link: ComponentProps<'span'>) {
  return (
    <div className="ds-browser">
      <div className="sc-tabs">
        <span>Coast films</span>
      </div>
      <div className="sc-address">videos.example/coast</div>
      <div className="ds-page">
        <div>
          <div className="ds-video" />
          <span className="ds-link" {...link}>
            {TITLE}
          </span>
          <small>24:10</small>
        </div>
        <div>
          <div className="ds-video" />
          <b>Harbour in fog</b>
          <small>8:32</small>
        </div>
      </div>
    </div>
  );
}

/** A link is dragged into the corner and the drop shelf takes it: loops while in view, until the visitor takes the link. */
export function ShelfScene() {
  const stage = useRef<HTMLDivElement>(null);
  const design = useRef<HTMLDivElement>(null);
  const pointer = useRef<HTMLDivElement>(null);
  const { reduced, playing, setPlaying, time, setTime } = useLoop(LENGTH, stage);
  // what the visitor does; null while the loop shows
  const [own, setOwn] = useState<View | null>(null);
  const frame = frameAt(time ?? (reduced ? REST : 0));
  const view = own ?? frame.view;
  const mine = own !== null;
  const back = mine && !own.held && !own.out;
  const spot = mine ? (back ? 'link' : undefined) : frame.phase.at;

  const point = (x: number, y: number) => {
    const { style, dataset } = pointer.current!;
    const width = design.current!.offsetWidth;
    style.transform = `translate(${x}px, ${y}px)`;
    // the label goes to the other side where it would be cut off or cover the shelf's words
    dataset.side = x > width - 130 || (y < 78 && x > width - 360) ? 'left' : 'right';
  };

  useLayoutEffect(() => {
    if (!spot) return;
    if (spot === 'corner') return point(design.current!.offsetWidth - 210, 44);
    const target = design.current!.querySelector<HTMLElement>(spot === 'link' ? '.ds-link' : `[data-format="${frame.view.on}"]`)!;
    const { x, y, width, height } = placeIn(design.current!, target);
    point(x + width * (spot === 'link' ? 0.5 : 0.42), y + height * 0.6);
  }, [spot, frame.view.on]);

  // Only what the shelf shows restarts the wait: moving from one format to the next does not.
  useEffect(() => {
    const next = own && follows(own);
    if (!next) return;
    const timer = setTimeout(() => setOwn((now) => (now && follows(now)?.view) ?? now), next.ms);
    return () => clearTimeout(timer);
  }, [own?.shelf, own?.out, own?.percent]);

  const move = (event: PointerEvent, held: View) => {
    const box = design.current!.getBoundingClientRect();
    const width = design.current!.offsetWidth;
    const scale = box.width / width;
    const [x, y] = [(event.clientX - box.left) / scale, (event.clientY - box.top) / scale];
    const shelf = design.current!.querySelector<HTMLElement>('.ds-shelf')!;
    point(x, y);

    const over = held.out ? x >= width - shelf.offsetWidth && y <= shelf.offsetHeight : x > width - 230 && y < 140;
    const row = over && held.shelf !== 'drop' && [...shelf.querySelectorAll<HTMLElement>('.ds-row')].find((row) => y >= row.offsetTop && y < row.offsetTop + row.offsetHeight);
    const on = row ? row.dataset.format : undefined;
    if (over && !held.out) setOwn(OVER);
    else if (over !== held.out || on !== held.on) setOwn({ ...held, out: over, on });
  };

  const release = (view: View) => own?.held && setOwn(view);

  return (
    <div className="sc ds">
      <p className="sr-only">
        Animation: a link is dragged out of a browser into the corner of the screen. The drop shelf comes out, reads the page and
        lists the formats with their sizes. The link is let go on 720p mp4, and the shelf shows the download with an Undo button.
      </p>
      <div className="ds-stage" ref={stage} aria-hidden>
        <div className="ds-design" ref={design} data-out={view.out || undefined}>
          <Hills viewBox="700 0 900 605" />
          <Page
            onPointerDown={(event) => {
              if (event.button) return;
              event.preventDefault();
              event.currentTarget.setPointerCapture(event.pointerId);
              setPlaying(false);
              setOwn(HELD);
              move(event, HELD);
            }}
            onPointerMove={(event) => own?.held && move(event, own)}
            onPointerUp={() => own && release(dropped(own))}
            onPointerCancel={() => own && release({ ...own, out: false, held: false })}
          />
          <div className="ds-corner">The corner you chose</div>
          <Shelf view={view} onUndo={() => mine && setOwn({ ...own, out: false, note: 'Undone. Nothing was downloaded.' })} />
          <div className="ds-pointer" ref={pointer} data-held={view.held || undefined} data-own={own?.held || undefined}>
            <svg className="sc-pointer" viewBox="0 0 24 24">
              <path d="M4 2v17l4.5-4.2 3 6.7 2.6-1.2-3-6.6H18z" />
            </svg>
            <span>videos.example</span>
          </div>
        </div>
      </div>
      <Steps
        labels={steps}
        current={mine ? undefined : frame.step}
        done={reduced ? 1 : frame.done}
        onPick={(step) => {
          setOwn(null);
          setTime(playing ? spanOf(step).start : spanOf(step).end - 1);
        }}
      />
      <div className="ds-under">
        <p role="status">{hintFor(own)}</p>
        {!reduced && (
          <PlayButton
            playing={playing}
            onClick={() => {
              setOwn(null);
              setPlaying(!playing);
            }}
          />
        )}
      </div>
    </div>
  );
}
