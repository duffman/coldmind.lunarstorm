import { serve } from '@desktop/bridge';

// Host events (menus, trays, timers, a window's onCloseQuery) arrive here.
// The page reaches the host through `@lunarstorm/api`, not through this backend.
serve((message) => {
  console.log(`${message.form}: ${message.target}.${message.event}`);
});
