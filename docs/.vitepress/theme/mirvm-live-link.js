// Browser-native `mirui-live` v2 live-link instance for the mirui docs Playground.
// Supports Web Serial, WebHID, and Web Bluetooth (BLE NUS) directly from the browser
// with zero native bridge and zero chip/vendor detection (protocol-only).

import { createLiveLinkStore } from './live/store.js';
import { WEB_LIVE_TRANSPORTS } from './live/transports/index.js';

export const miruiLiveLink = createLiveLinkStore(WEB_LIVE_TRANSPORTS, {
  defaultTransportId: 'webserial',
  storagePrefix: 'mirui-playground:live',
  autoConnect: true,
});
