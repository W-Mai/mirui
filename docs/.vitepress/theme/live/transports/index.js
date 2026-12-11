// Browser-native transport registry (no native bridge / socket required):
// Web Serial (USB-CDC / UART), WebHID (Raw HID), and Web Bluetooth (BLE NUS).

import { webSerialTransport } from './webserial.js';
import { webHidTransport } from './webhid.js';
import { webBleTransport } from './webble.js';

export { webSerialTransport, webHidTransport, webBleTransport };

export const WEB_LIVE_TRANSPORTS = [
  webSerialTransport,
  webHidTransport,
  webBleTransport,
];

export function getWebTransportProvider(id) {
  return WEB_LIVE_TRANSPORTS.find((t) => t.id === id) || webSerialTransport;
}
