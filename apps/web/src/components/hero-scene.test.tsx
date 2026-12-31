import { expect, test } from 'bun:test';
import { renderToStaticMarkup } from 'react-dom/server';
import { Desk, frameAt, HeroScene, LENGTH } from './hero-scene';

const html = (time: number) => renderToStaticMarkup(<Desk {...frameAt(time).view} />);
/** Every value of the loop once, in the order it comes. */
const order = <T,>(read: (time: number) => T) => {
  const seen: T[] = [];
  for (let time = 0; time < LENGTH; time += 50) if (!seen.length || seen.at(-1) !== read(time)) seen.push(read(time));
  return seen;
};

test('goes from the video to the named file, one step after the other', () => {
  expect(order((time) => frameAt(time).step)).toEqual([0, 1, 2, 3, 4]);
  for (let time = 0; time < LENGTH; time += 50) {
    expect(frameAt(time).done).toBeGreaterThan(0);
    expect(frameAt(time).done).toBeLessThanOrEqual(1);
    expect(html(time)).not.toContain('100%');
  }
});

test('starts on the whole desktop and goes into the window in use', () => {
  expect(order((time) => frameAt(time).view.look)).toEqual([undefined, 'browser', 'app', undefined, 'app']);
  expect(order((time) => frameAt(time).view.front)).toEqual(['browser', 'app', 'folder']);
});

test('the extension bar comes over the video, takes a preset and says that it is added', () => {
  expect(order((time) => frameAt(time).view.bar)).toEqual([undefined, 'ready', 'menu', 'added', undefined]);
  expect(html(0)).not.toContain('Video Best');
  const menu = html(LENGTH * 0.25);
  expect(menu).toContain('Download with preset');
  expect(menu).toContain('Video 1080p');
});

test('rests on the new file in the folder', () => {
  const last = html(LENGTH - 1);
  expect(last).toContain('Harbour walk, part 1 [a1b2c3].mp4');
  expect(last).toContain('data-window="folder" data-front="true"');
  expect(last).not.toContain('Downloading');
});

test('the static page has the description, every step and the pause button', () => {
  const page = renderToStaticMarkup(<HeroScene />);
  expect(page.match(/aria-current="step"/g)).toHaveLength(1);
  for (const text of ['Point at a video', 'Pick a preset', 'ytdlpd takes it', 'It downloads', 'A named file', 'Pause', 'Animation:']) expect(page).toContain(text);
});
