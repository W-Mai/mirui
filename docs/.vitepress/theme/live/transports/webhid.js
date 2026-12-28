// Direct browser WebHID transport (raw HID report framing carrying COBS + CRC16 byte stream).
// Report layout: byte[0] = payload length (0..=reportSize-1), byte[1..1+len] = COBS stream bytes.

import { LiveWireClient } from '../client.js';

const DEFAULT_REPORT_BYTES = 64;

export const webHidTransport = {
  id: 'webhid',
  label: 'WebHID (Raw HID)',
  labelZh: 'WebHID (HID 直连)',
  shortLabel: 'HID',
  description: 'Direct browser USB Raw HID report framing (length-prefixed COBS)',
  descriptionZh: '浏览器直连 USB Raw HID（定长报告承载 COBS 流）',
  needsUserGesture: true,
  isSupported: () => typeof navigator !== 'undefined' && 'hid' in navigator,

  create(onEvent) {
    let device = null;
    let client = null;
    let reportId = 0;
    let reportSize = DEFAULT_REPORT_BYTES;
    let onInputReport = null;
    let onDisconnect = null;

    const cleanup = async (notify = true, errMsg = '') => {
      if (device && onInputReport) {
        device.removeEventListener('inputreport', onInputReport);
      }
      if (onDisconnect && typeof navigator !== 'undefined' && navigator.hid) {
        navigator.hid.removeEventListener('disconnect', onDisconnect);
      }
      onInputReport = null;
      onDisconnect = null;
      try {
        if (client) await client.close();
      } catch {}
      try {
        if (device?.opened) await device.close();
      } catch {}
      client = null;
      device = null;
      if (notify) {
        onEvent({ type: 'serial_status', connected: false, port: '', error: errMsg });
      }
    };

    const detectReportShape = (dev) => {
      let outId = 0;
      let outSize = DEFAULT_REPORT_BYTES;
      for (const col of dev.collections || []) {
        const rep = (col.outputReports || [])[0];
        if (rep) {
          outId = rep.reportId || 0;
          const totalBits = (rep.items || []).reduce(
            (sum, item) => sum + (item.reportSize || 0) * (item.reportCount || 0),
            0,
          );
          if (totalBits >= 16) outSize = Math.max(8, Math.min(64, Math.ceil(totalBits / 8)));
          break;
        }
      }
      return { outId, outSize };
    };

    const openDevice = async (dev) => {
      device = dev;
      if (!device.opened) await device.open();
      const shape = detectReportShape(device);
      reportId = shape.outId;
      reportSize = shape.outSize;
      const chunkMax = Math.max(1, reportSize - 1);

      client = new LiveWireClient(
        {
          maxFrameBytes: 300,
          writeBytes: async (bytes) => {
            if (!device?.opened) throw new Error('WebHID device closed');
            for (let off = 0; off < bytes.length; off += chunkMax) {
              const slice = bytes.subarray(off, Math.min(off + chunkMax, bytes.length));
              const report = new Uint8Array(reportSize);
              report[0] = slice.length;
              report.set(slice, 1);
              await device.sendReport(reportId, report);
            }
          },
          close: async () => {},
        },
        onEvent,
      );

      onInputReport = (ev) => {
        const raw = new Uint8Array(ev.data.buffer, ev.data.byteOffset, ev.data.byteLength);
        if (raw.length < 2) return;
        const len = Math.min(raw[0], raw.length - 1);
        if (len > 0) client?.feedBytes(raw.subarray(1, 1 + len));
      };
      device.addEventListener('inputreport', onInputReport);

      onDisconnect = (ev) => {
        if (ev.device === device) cleanup(true, '');
      };
      navigator.hid.addEventListener('disconnect', onDisconnect);

      const label = device.productName || `HID ${device.vendorId.toString(16)}:${device.productId.toString(16)}`;
      onEvent({ type: 'serial_status', connected: true, port: label, error: '' });
      client.hello(1500).catch(() => client?.ping());
    };

    const connect = async ({ interactive = true } = {}) => {
      if (!webHidTransport.isSupported()) {
        onEvent({ type: 'serial_status', connected: false, port: '', error: 'Browser does not support WebHID' });
        return;
      }
      await cleanup(false);
      try {
        let chosen = null;
        if (!interactive) {
          const granted = await navigator.hid.getDevices();
          chosen = granted[0] || null;
          if (!chosen) return;
        } else {
          const picked = await navigator.hid.requestDevice({ filters: [] });
          chosen = picked?.[0] || null;
        }
        if (chosen) await openDevice(chosen);
      } catch (err) {
        if (err?.name === 'NotAllowedError' || err?.name === 'NotFoundError') return;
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
