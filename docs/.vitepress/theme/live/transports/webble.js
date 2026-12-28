// Direct browser Web Bluetooth (BLE) transport over Nordic UART Service (NUS).
// Protocol-only: discovers any BLE peripheral advertising NUS (`6e400001-...`) speaking `mirui-live`.

import { LiveWireClient } from '../client.js';

export const NUS_SERVICE_UUID = '6e400001-b5a3-f393-e0a9-e50e24dcca9e';
export const NUS_RX_CHAR_UUID = '6e400002-b5a3-f393-e0a9-e50e24dcca9e'; // Host -> Device write
export const NUS_TX_CHAR_UUID = '6e400003-b5a3-f393-e0a9-e50e24dcca9e'; // Device -> Host notify

// A 224-byte chunk with transfer identity, offset, CRC and COBS consumes
// 243 bytes. A 247-byte ATT MTU can carry it in one write.
// Falls back automatically to 20B with ATT write-response on legacy 23B MTU links.
const BLE_INITIAL_CHUNK = 244;
const BLE_FALLBACK_CHUNK = 20;

export const webBleTransport = {
  id: 'webble',
  label: 'Web Bluetooth (BLE)',
  labelZh: 'Web 蓝牙 (BLE NUS)',
  shortLabel: 'BLE',
  description: 'Any BLE peripheral exposing Nordic UART Service (NUS)',
  descriptionZh: '直连任意支持 BLE Nordic UART Service (NUS) 的设备',
  needsUserGesture: true,
  isSupported: () => typeof navigator !== 'undefined' && 'bluetooth' in navigator,

  create(onEvent) {
    let device = null;
    let rxChar = null;
    let txChar = null;
    let client = null;
    let onNotify = null;
    let onGattDisconnected = null;

    const cleanup = async (notify = true, errMsg = '') => {
      if (txChar && onNotify) {
        try {
          txChar.removeEventListener('characteristicvaluechanged', onNotify);
          await txChar.stopNotifications();
        } catch {}
      }
      if (device && onGattDisconnected) {
        device.removeEventListener('gattserverdisconnected', onGattDisconnected);
      }
      onNotify = null;
      onGattDisconnected = null;
      try {
        if (client) await client.close();
      } catch {}
      try {
        if (device?.gatt?.connected) device.gatt.disconnect();
      } catch {}
      rxChar = null;
      txChar = null;
      client = null;
      device = null;
      if (notify) {
        onEvent({ type: 'serial_status', connected: false, port: '', error: errMsg });
      }
    };

    const connect = async ({ interactive = true } = {}) => {
      if (!webBleTransport.isSupported()) {
        onEvent({
          type: 'serial_status',
          connected: false,
          port: '',
          error: 'Browser does not support Web Bluetooth',
        });
        return;
      }
      if (!interactive) return; // Web Bluetooth requires explicit user gesture
      await cleanup(false);

      try {
        device = await navigator.bluetooth.requestDevice({
          filters: [{ services: [NUS_SERVICE_UUID] }],
          optionalServices: [NUS_SERVICE_UUID],
        });

        onGattDisconnected = () => cleanup(true, '');
        device.addEventListener('gattserverdisconnected', onGattDisconnected);

        const server = await device.gatt.connect();
        const service = await server.getPrimaryService(NUS_SERVICE_UUID);
        rxChar = await service.getCharacteristic(NUS_RX_CHAR_UUID);
        txChar = await service.getCharacteristic(NUS_TX_CHAR_UUID);

        const hasWithoutResp = Boolean(rxChar.properties?.writeWithoutResponse && rxChar.writeValueWithoutResponse);
        const hasWithResp = Boolean(rxChar.properties?.write && rxChar.writeValueWithResponse);
        let chunkLimit = BLE_INITIAL_CHUNK;

        // The Live window provides flow control for unfragmented writes.
        // On smaller links wait for each fragment to leave the ATT queue.
        const writeSlice = async (slice) => {
          if (chunkLimit > BLE_FALLBACK_CHUNK && hasWithoutResp) {
            await rxChar.writeValueWithoutResponse(slice);
          } else if (hasWithResp) {
            await rxChar.writeValueWithResponse(slice);
          } else if (hasWithoutResp) {
            await rxChar.writeValueWithoutResponse(slice);
          } else {
            await rxChar.writeValue(slice);
          }
        };

        client = new LiveWireClient(
          {
            maxFrameBytes: 244,
            maxWindow: 6,
            ackTimeoutMs: 3500,
            writeBytes: async (bytes) => {
              if (!rxChar || !device?.gatt?.connected) throw new Error('BLE disconnected');
              let off = 0;
              while (off < bytes.length) {
                const len = Math.min(chunkLimit, bytes.length - off);
                const slice = bytes.subarray(off, off + len);
                try {
                  await writeSlice(slice);
                  off += len;
                } catch (err) {
                  if (chunkLimit > BLE_FALLBACK_CHUNK && device?.gatt?.connected) {
                    chunkLimit = BLE_FALLBACK_CHUNK;
                    continue;
                  }
                  throw err;
                }
              }
            },
            close: async () => {},
          },
          onEvent,
        );

        onNotify = (ev) => {
          const dv = ev.target?.value;
          if (!dv || !dv.byteLength) return;
          const bytes = new Uint8Array(dv.buffer, dv.byteOffset, dv.byteLength);
          client?.feedBytes(bytes);
        };
        txChar.addEventListener('characteristicvaluechanged', onNotify);
        await txChar.startNotifications();

        const label = device.name || 'BLE Device';
        onEvent({ type: 'serial_status', connected: true, port: label, error: '' });
        client.hello(2000).catch(() => client?.ping());
      } catch (err) {
        if (err?.name === 'NotFoundError') return; // user cancelled
        await cleanup(true, String(err?.message || err));
      }
    };

    return {
      connect,
      reconnect: () => connect({ interactive: true }),
      disconnect: () => cleanup(true, ''),
      uploadMirx: (bytes, opts = {}) => client?.uploadModule(bytes, opts),
      selectPreview: (index, valid) => client?.selectPreview(index, valid),
      setTheme: (dark, theme) => client?.setTheme(dark, theme),
      setColorToken: (name, r, g, b, a = 255) => client?.setColorToken(name, r, g, b, a),
      resetColorTokens: () => client?.resetColorTokens(),
      setLocale: (tag) => client?.setLocale(tag),
      setXray: (payload) => client?.setXray(payload),
      sendPointer: (kind, x, y) => client?.sendPointer(kind, x, y),
      setModelField: (slot, fieldIdx, value, kind = '') => client?.setModelField(slot, fieldIdx, value, kind),
      setPlayback: (paused, timeScale) => client?.setPlayback(paused, timeScale),
      setPowerLevel: (level) => client?.setPowerLevel(level),
      pinModule: (pin) => client?.pinModule(pin),
      queryLayout: () => client?.queryLayout(),
      queryModels: () => client?.queryModels(),
      queryCaps: () => client?.queryCaps(),
      queryApiDesc: (namespace, timeoutMs) => client?.queryApiDesc(namespace, timeoutMs),
    };
  },
};
