/** Backend forms, control properties, and event dispatch over the desktop bridge. */
import { restored, serve, setProperty } from '@desktop/bridge';

export const APPLICATION = '@application';

// The compiler consumes these decorators before loading a form module.
export function outlet(..._args: unknown[]): void {}
export function action(..._args: unknown[]): void {}

type Values = Record<string, unknown>;
type Controls = Record<string, [string, Values]>;
type Connections = Record<string, string[]>;
type Definition = {
  create: new (name: string, controls: Controls) => Form;
  controls: Controls;
  connections: Connections;
  actions: Record<string, string[]>;
};
type Project = {
  application: { mainForm: string; connections: Connections };
  forms: Record<string, Definition>;
};

// A class may call super() explicitly. Construction still receives its generated
// name and control table before the class's field initializers run.
let constructing: { name: string; controls: Controls } | undefined;

/** A named control whose property writes are sent to its owning WebView. */
export class Control {
  readonly values: Values;

  constructor(form: string, readonly name: string, values: Values) {
    this.values = values;
    for (const prop of Object.keys(values)) {
      Object.defineProperty(this, prop, {
        get: () => this.values[prop],
        set: (value: unknown) => {
          this.values[prop] = value;
          setProperty(form, name, prop, value);
        },
      });
    }
  }

  /** Accept only the properties present in the generated control table. */
  receive(props: Values): void {
    for (const prop of Object.keys(props)) {
      if (Object.hasOwn(this.values, prop)) this.values[prop] = props[prop];
    }
  }
}

/** Base of a developer's form class. */
export class Form {
  readonly name: string;
  readonly controls = new Map<string, Control>();

  constructor(name = constructing?.name, controls = constructing?.controls) {
    if (!name || !controls) throw new Error('A form must be created by the generated application');
    this.name = name;
    const carried = restored(name) as Record<string, Values>;
    for (const [control, [, values]] of Object.entries(controls)) {
      const initial = { ...values };
      for (const prop of Object.keys(initial)) {
        if (Object.hasOwn(carried[control] ?? {}, prop)) initial[prop] = carried[control][prop];
      }
      this.controls.set(control, new Control(name, control, initial));
    }
  }

  protected find<T = unknown>(name: string): T {
    const control = this.controls.get(name);
    if (!control) throw new Error(`Unknown control: ${name}`);
    return control as T;
  }
}

/** The base of a unified form module (`@outlet`, `@action`, `content()`); the same class as `Form`. */
export { Form as View };

/** Instantiates forms and dispatches only the generated event connections. */
export function start(project: Project): void {
  const forms = new Map<string, Form>();
  for (const [name, definition] of Object.entries(project.forms)) {
    constructing = { name, controls: definition.controls };
    try {
      forms.set(name, new definition.create(name, definition.controls));
    } finally {
      constructing = undefined;
    }
  }

  serve(async (message) => {
    const application = message.form === APPLICATION;
    const name = application ? project.application.mainForm : message.form;
    const form = forms.get(name);
    if (!form) return undefined;
    const payload = message.payload as { props?: Values; args?: unknown } | undefined;
    if (payload?.props) form.controls.get(message.target)?.receive(payload.props);
    const closeQuery = message.request && message.event === 'onCloseQuery' ? { cancel: false } : undefined;
    const connections = application ? project.application.connections : project.forms[name].connections;
    const handlers = connections[`${message.target}.${message.event}`] ?? [];
    let result: unknown;
    for (const name of handlers) {
      const handler = (form as unknown as Record<string, (args: unknown) => unknown>)[name];
      if (typeof handler !== 'function') throw new Error(`Unknown handler: ${form.name}.${name}`);
      result = await handler.call(form, closeQuery ?? (payload?.args === undefined ? message.payload : payload.args));
    }
    return result ?? closeQuery;
  });
}
