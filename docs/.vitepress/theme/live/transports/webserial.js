// Direct browser Web Serial API transport (Chrome / Edge, zero native bridge required).
// Protocol-only: connects to any USB-CDC / UART device speaking `mirui-live` (COBS + CRC16).

import { LiveWireClient } from '../client.js';

export const webSerialTransport = {
  id: 'webserial',
  label: 'Web Serial (USB)',
  labelZh: 'Web Serial (串口直连)',
  shortLabel: 'Serial',
  description: 'Any USB-CDC / UART device speaking mirui-live',
  descriptionZh: '直连任意支持 mirui-live 协议的串口设备',
  needsUserGesture: true,
  isSupported: () => typeof navigator !== 'undefined' && 'serial' in navigator,

  create(onEvent, options = {}) {
    let port = null;
    let reader = null;
    let writer = null;
    let client = null;
    let closing = false;

    const withTimeout = (promise, ms = 400) =>
      Promise.race([
        promise,
        new Promise((resolve) => setTimeout(resolve, ms)),
      ]);

    const cleanup = async (notify = true, errMsg = '') => {
      if (closing) return;
      closing = true;
      const curReader = reader;
      const curWriter = writer;
      const curClient = client;
      const curPort = port;
      reader = null;
      writer = null;
      client = null;
      port = null;
      try {
        if (curReader) await withTimeout(curReader.cancel());
      } catch {}
      try {
        curReader?.releaseLock();
      } catch {}
      try {
        if (curWriter) await withTimeout(curWriter.abort());
      } catch {}
      try {
        curWriter?.releaseLock();
      } catch {}
      try {
        if (curClient) await withTimeout(curClient.close());
      } catch {}
      try {
        if (curPort) await withTimeout(curPort.close());
      } catch {}
      if (notify) {
        onEvent({ type: 'serial_status', connected: false, port: '', error: errMsg });
      }
    };

    const openPort = async (targetPort) => {
      closing = false;
      port = targetPort;
      const baudRate = Number(options.baudRate || 115200);
      await port.open({ baudRate });

      const info = port.getInfo ? port.getInfo() : {};
      const label = info.usbVendorId
        ? `USB ${info.usbVendorId.toString(16).padStart(4, '0')}:${(info.usbProductId || 0).toString(16).padStart(4, '0')}`
        : `Serial @${baudRate}`;

      writer = port.writable.getWriter();
      reader = port.readable.getReader();

      client = new LiveWireClient(
        {
          maxFrameBytes: 300,
          writeBytes: async (bytes) => {
            if (!writer) throw new Error('WebSerial writer closed');
            await writer.write(bytes);
          },
          close: async () => {},
        },
        onEvent,
      );

      (async () => {
        try {
          while (!closing && reader) {
            const { value, done } = await reader.read();
            if (done) break;
            if (value && value.length) client?.feedBytes(value);
          }
        } catch (err) {
          if (!closing) {
            await cleanup(true, String(err?.message || err));
            return;
          }
        }
        if (!closing) await cleanup(true, '');
      })();

      onEvent({ type: 'serial_status', connected: true, port: label, error: '' });
      client
        .hello(1500)
        .catch(() => (closing ? null : client?.hello(1500)))
        .catch((err) => {
          if (!closing) {
            onEvent({ type: 'transport_error', error: String(err?.message || err) });
          }
        });
    };

    const connect = async ({ interactive = true } = {}) => {
      if (!webSerialTransport.isSupported()) {
        onEvent({ type: 'serial_status', connected: false, port: '', error: 'Browser does not support Web Serial' });
        return;
      }
      await cleanup(false);
      try {
        let chosen = null;
        if (!interactive) {
          const granted = await navigator.serial.getPorts();
          chosen = granted[0] || null;
          if (!chosen) return;
        } else {
          // Protocol-only: no vendor/chip filter, allow any serial device speaking mirui-live.
          chosen = await navigator.serial.requestPort();
        }
        if (chosen) await openPort(chosen);
      } catch (err) {
        if (err?.name === 'NotFoundError') return;
        onEvent({ type: 'serial_status', connected: false, port: '', error: String(err?.message || err) });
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
