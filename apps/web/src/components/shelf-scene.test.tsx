import { expect, test } from 'bun:test';
import { renderToStaticMarkup } from 'react-dom/server';
import { dropped, follows, frameAt, HELD, LENGTH, OVER, REST, Shelf, ShelfScene, type View } from './shelf-scene';

const html = (view: View) => renderToStaticMarkup(<Shelf view={view} />);

test('a link is dragged, held, let go on a format and downloads, one step after the other', () => {
  const steps: number[] = [];
  for (let time = 0; time < LENGTH; time += 50) {
    const frame = frameAt(time);
    if (steps.at(-1) !== frame.step) steps.push(frame.step);
    expect(html(frame.view)).not.toContain('100%');
  }
  expect(steps).toEqual([0, 1, 2, 3]);
  expect(frameAt(0).view.out).toBe(false);
  expect(html(frameAt(LENGTH - 1).view)).toContain('720p mp4');
});

test('without motion it rests on the open shelf, over a format', () => {
  const { view } = frameAt(REST);
  expect(view).toMatchObject({ shelf: 'ready', out: true, on: '720p mp4' });
  expect(html(view)).toContain('data-format="720p mp4" data-on="true"');
});

test('held over the shelf, it reads the page after 250 ms and then shows the sizes', () => {
  const reading = follows(OVER)!;
  expect(reading.ms).toBe(250);
  expect(reading.view.shelf).toBe('read');
  expect(follows(reading.view)!.view).toMatchObject({ shelf: 'ready', out: true });
  expect(follows(HELD)).toBeUndefined();
});

test('the format under the pointer is what downloads, the top takes the default', () => {
  expect(dropped({ ...OVER, shelf: 'ready', on: 'mp3' })).toMatchObject({ shelf: 'done', on: 'mp3', out: true, held: false });
  expect(dropped(OVER)).toMatchObject({ shelf: 'done', on: '1080p mp4' });
});

test('let go outside or on Decide later, nothing downloads', () => {
  expect(dropped(HELD)).toMatchObject({ out: false, held: false });
  const later = dropped({ ...OVER, shelf: 'ready', on: 'later' });
  expect(later).toMatchObject({ out: false, held: false });
  expect(later.note).toContain('not started');
});

test('after a drop the shelf stays for about 3 seconds, as it says, and leaves', () => {
  let view = dropped(OVER);
  let ms = 0;
  for (let next = follows(view); next; next = follows(view)) {
    ms += next.ms;
    view = next.view;
  }
  expect(ms).toBeGreaterThanOrEqual(3000);
  expect(ms).toBeLessThan(3500);
  expect(view).toMatchObject({ out: false, held: false });
});

test('the static page has the description, every step, the pause button and the invitation', () => {
  const page = renderToStaticMarkup(<ShelfScene />);
  expect(page.match(/aria-current="step"/g)).toHaveLength(1);
  for (const text of ['Drag a link', 'Hold it there', 'Let go on a format', 'It downloads', 'Pause', 'Animation:', 'Take the link yourself']) expect(page).toContain(text);
});
