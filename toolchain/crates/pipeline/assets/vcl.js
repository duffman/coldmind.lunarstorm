// DOM controls for generated forms. The desktop shell owns transport and state.

/** The visual tags; a pipeline test keeps them equal to `frontend::VISUAL`. */
const TAGS = [
  'form', 'panel', 'groupbox', 'scrollbox', 'pagecontrol', 'tabsheet', 'splitter', 'toolbar', 'statusbar', 'label',
  'image', 'progressbar', 'button', 'edit', 'memo', 'checkbox', 'radiogroup', 'combobox', 'trackbar', 'listbox',
  'listview', 'column', 'treeview',
];

/** Builds the element tree emitted by the form compiler. */
export const h = (type, props, ...children) => ({ type, props: { ...props, children } });
export const C = Object.fromEntries(TAGS.map(tag => [tag, tag]));

function create(type, props, zebra) {
  const tags = { button: 'button', edit: 'input', memo: 'textarea', checkbox: 'input', combobox: 'select', listbox: 'select', image: 'img', progressbar: 'progress', trackbar: 'input' };
  const el = document.createElement(tags[type] ?? 'div');
  el.className = `vcl-${type}`;
  if (props.name) el.dataset.name = props.name;
  if (type === 'checkbox') el.type = 'checkbox';
  if (type === 'trackbar') el.type = 'range';
  if (type === 'listbox') el.size = 8;
  const emit = (event, values) => {
    if (el.disabled || !props.name || (props.events && !props.events.includes(event))) return;
    zebra.emit(props.name, event, props.outlet === false ? undefined : values);
  };
  if (type === 'button') el.onclick = () => emit('onClick');
  if (type === 'edit' || type === 'memo') el.oninput = () => emit('onChange', { text: el.value });
  if (type === 'checkbox') el.onchange = () => emit('onChange', { checked: el.checked });
  if (type === 'combobox' || type === 'listbox') el.onchange = () => emit('onChange', { itemIndex: el.selectedIndex });
  if (type === 'trackbar') el.oninput = () => emit('onChange', { position: Number(el.value) });
  if (props.popupMenu) el.oncontextmenu = (event) => {
    event.preventDefault();
    emit('onContextPopup');
  };
  const containers = ['form', 'panel', 'groupbox', 'scrollbox', 'pagecontrol', 'tabsheet', 'toolbar'];
  const set = (values) => {
    for (const [key, value] of Object.entries(values)) {
      if (key === 'visible') el.hidden = !value;
      else if (key === 'enabled') {
        el.disabled = !value;
        el.setAttribute('aria-disabled', String(!value));
      } else if (key === 'caption' && !containers.includes(type)) {
        el.textContent = String(value);
      } else if (key === 'text') el.value = value;
      else if (key === 'checked') el.checked = value;
      else if (key === 'placeholder') el.placeholder = value;
      else if (key === 'hint') el.title = value;
      else if (key === 'items' && (type === 'combobox' || type === 'listbox')) {
        el.replaceChildren(...value.map(text => {
          const option = document.createElement('option');
          option.textContent = text;
          return option;
        }));
      } else if (key === 'itemIndex') el.selectedIndex = value;
      else if (key === 'position' && type === 'trackbar') el.value = value;
      else if (['min', 'max', 'value'].includes(key)) el[key] = value;
      else if (['width', 'height', 'gap', 'padding'].includes(key)) el.style[key] = `${value}px`;
      else if (key === 'layout') el.style.flexDirection = value === 'row' ? 'row' : 'column';
      else if (key === 'align' && value === 'client') el.style.flex = '1 1 auto';
    }
  };
  set(props);
  return { el, set };
}

/** Mounts the current form and remounts it after a development refresh. */
export async function mount(load) {
  const zebra = window.zebra;
  const root = document.getElementById('root');
  if (!zebra || !root) throw new Error('The form needs the desktop shell and a root element');
  let generation = 0;
  let off = () => {};
  const render = async (stamp) => {
    const current = ++generation;
    const module = await load(zebra.windowId, stamp);
    if (current !== generation) return;
    const controls = new Map();
    const build = ({ type, props }) => {
      const control = create(type, props, zebra);
      if (props.name) controls.set(props.name, control);
      for (const child of props.children ?? []) control.el.appendChild(build(child));
      return control.el;
    };
    const tree = build(module.default());
    const apply = (values) => {
      for (const [name, props] of Object.entries(values)) controls.get(name)?.set(props);
    };
    off();
    root.replaceChildren(tree);
    apply(zebra.state);
    off = zebra.onUpdate(apply);
  };
  const unrefresh = zebra.onRefresh(stamp => { render(stamp).catch(error => { throw error; }); });
  try {
    await render();
  } catch (error) {
    unrefresh();
    throw error;
  }
  return () => {
    generation += 1;
    off();
    unrefresh();
    root.replaceChildren();
  };
}
