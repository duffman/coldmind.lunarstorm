// Exercises the generated backend and browser runtimes against their bridge contracts.
import { describe, expect, mock, test } from 'bun:test';

const writes: unknown[][] = [];
let dispatch: (message: any) => Promise<unknown>;
let carried: Record<string, unknown> = {};
mock.module('@desktop/bridge', () => ({
  restored: () => carried,
  setProperty: (...args: unknown[]) => writes.push(args),
  serve: (handler: typeof dispatch) => { dispatch = handler; },
}));
const { Form, start } = await import('../assets/forms');
const { h, C, mount } = await import('../assets/vcl.js');

class Element {
  children: Element[] = [];
  dataset: Record<string, string> = {};
  style: Record<string, string> = {};
  attributes: Record<string, string> = {};
  textContent = '';
  value = '';
  disabled = false;
  onclick?: () => void;
  oninput?: () => void;
  constructor(readonly tagName: string) {}
  appendChild(child: Element) { this.children.push(child); return child; }
  replaceChildren(...children: Element[]) { this.children = children; }
  setAttribute(name: string, value: string) { this.attributes[name] = value; }
}

describe('generated form runtime', () => {
  test('restores outlets, dispatches connected actions and returns request answers', async () => {
    writes.length = 0;
    carried = { greeting: { caption: 'carried', injected: true } };
    class Main extends Form {
      constructor() { super(); }
      greeting = this.find<{ caption: string }>('greeting');
      count() { this.greeting.caption += '!'; }
      async finish(query: { cancel: boolean }) { await Promise.resolve(); query.cancel = true; }
      changed() { this.greeting.caption = this.find<{ text: string }>('edit').text; }
      hidden() { throw new Error('An unconnected method was called'); }
    }
    start({
      application: { mainForm: 'Main', connections: { '@application.onReady': ['count'] } },
      forms: {
        Main: {
          create: Main,
          controls: { greeting: ['label', { caption: 'literal' }], edit: ['edit', { text: '' }] },
          connections: { 'button.onClick': ['count'], 'Main.onCloseQuery': ['count', 'finish'], 'edit.onChange': ['changed'] },
          actions: {},
        },
      },
    });
    await dispatch({ form: 'Main', target: 'button', event: 'onClick', payload: {} });
    expect(writes).toEqual([['Main', 'greeting', 'caption', 'carried!']]);
    await dispatch({ form: 'Main', target: 'edit', event: 'onChange', payload: { props: { text: 'typed', injected: true } } });
    expect(writes.at(-1)).toEqual(['Main', 'greeting', 'caption', 'typed']);
    expect(await dispatch({ form: 'Main', target: 'Main', event: 'onCloseQuery', request: true, payload: {} })).toEqual({ cancel: true });
    await dispatch({ form: '@application', target: '@application', event: 'onReady', payload: {} });
    expect(writes.at(-1)).toEqual(['Main', 'greeting', 'caption', 'typed!!']);
    expect(await dispatch({ form: 'Main', target: 'hidden', event: 'onClick', payload: {} })).toBeUndefined();
  });

  test('renders a form, emits clicks, applies updates, and unsubscribes after refresh', async () => {
    const root = new Element('div');
    const updates = new Set<(values: any) => void>();
    const refreshes = new Set<(stamp: number) => void>();
    const events: unknown[][] = [];
    const zebra = {
      windowId: 'Main', state: { greeting: { caption: 'restored' } },
      emit: (...args: unknown[]) => events.push(args),
      onUpdate: (fn: (values: any) => void) => { updates.add(fn); return () => updates.delete(fn); },
      onRefresh: (fn: (stamp: number) => void) => { refreshes.add(fn); return () => refreshes.delete(fn); },
    };
    Object.assign(globalThis, {
      window: { zebra },
      document: { createElement: (tag: string) => new Element(tag), getElementById: () => root },
    });
    const loads: unknown[][] = [];
    const unmount = await mount(async (...args: unknown[]) => {
      loads.push(args);
      return { default: () => h(C.form, { name: 'Main' },
        h(C.label, { name: 'greeting', caption: 'literal' }),
        h(C.button, { name: 'count', caption: 'Count', events: ['onClick'], outlet: false }),
        h(C.edit, { name: 'local', events: ['onChange'], outlet: false }),
        h(C.button, { name: 'quiet', caption: 'Quiet', events: [] })) };
    });
    const [label, button, edit, quiet] = root.children[0].children;
    expect(label.textContent).toBe('restored');
    button.onclick!();
    edit.value = 'local only';
    edit.oninput!();
    quiet.onclick!();
    expect(events).toEqual([['count', 'onClick', undefined], ['local', 'onChange', undefined]]);
    updates.forEach(fn => fn({ greeting: { caption: 'Count 1' } }));
    expect(label.textContent).toBe('Count 1');
    refreshes.forEach(fn => fn(2));
    await Promise.resolve();
    await Promise.resolve();
    expect(loads).toEqual([['Main', undefined], ['Main', 2]]);
    expect(updates.size).toBe(1);
    expect(root.children[0].children[0]).not.toBe(label);
    unmount();
    expect(updates.size).toBe(0);
    expect(refreshes.size).toBe(0);
    expect(root.children).toEqual([]);
  });
});
