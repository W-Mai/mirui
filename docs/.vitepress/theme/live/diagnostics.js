export function nativeIssueText(issue, zh) {
  const name = issue.namespace;
  const call = `${name}#${issue.local_id}`;
  switch (issue.kind) {
    case 'call':
      return zh ? `设备缺少原生调用 ${call}` : `Missing native call ${call}`;
    case 'component':
      return zh ? `设备不支持组件查询 ${call}` : `Component query unavailable for ${call}`;
    case 'version':
      return zh ? `${name} 需要 v${issue.version}，设备提供 v${issue.available}`
        : `${name} requires v${issue.version}, device has v${issue.available}`;
    case 'fingerprint':
      return zh ? `${name} 需要指纹 ${issue.fingerprint}，设备提供 ${issue.available}`
        : `${name} requires fingerprint ${issue.fingerprint}, device has ${issue.available}`;
    default:
      return zh ? `设备缺少命名空间 ${name}` : `Missing namespace ${name}`;
  }
}

function projectionWarning(report, zh) {
  if (report.projective === false) {
    return zh ? '设备仅支持仿射绘制。这里的 3D 变换可能需要投影。'
      : 'This device supports affine drawing only. A 3D transform may need projection.';
  }
  return zh ? '设备未报告投影能力。这里的 3D 变换可能需要投影。'
    : 'This device did not report projection support. A 3D transform may need projection.';
}

export function deviceSummary(report, zh) {
  const { status, issues = [], bytes, limit } = report;
  switch (status) {
    case 'ready':
      return zh ? '包大小和原生调用检查通过' : 'Size and native calls checked';
    case 'review':
      return projectionWarning(report, zh) + (zh ? '自动发送已暂停。' : ' Automatic uploads paused.');
    case 'too_large':
      return zh ? `模块 ${bytes} B，超过设备上限 ${limit} B` : `Module is ${bytes} B, device limit is ${limit} B`;
    case 'blocked':
      return nativeIssueText(issues[0], zh) + (issues.length > 1
        ? (zh ? `，共 ${issues.length} 项` : ` (+${issues.length - 1})`) : '');
    case 'unsupported':
      return zh ? '设备只能检查包大小，未确认原生调用。自动发送已暂停。'
        : 'Only size can be checked. Native calls are unverified. Automatic uploads paused.';
    case 'invalid_module':
      return zh ? '模块校验失败，已停止发送' : 'Invalid module. Upload blocked.';
    case 'pending':
      return zh ? '等待当前代码编译' : 'Waiting for the current build';
    case 'querying':
      return zh ? '正在读取设备能力' : 'Reading device capabilities';
    case 'connecting':
      return zh ? '等待设备握手' : 'Waiting for device handshake';
    case 'offline':
      return '';
    default:
      return zh ? '设备能力未确认，已暂停发送' : 'Device capabilities unverified. Uploads paused.';
  }
}

export function diagnosticTone(list, fallback = '') {
  if (!list?.length) return fallback;
  return list.every(item => item.severity === 'warning') ? 'warn' : 'err';
}

// Only join errors with uses of the same emitted import. A dependency can
// also fail without a call site, in which case the device panel reports it.
export function deviceDiagnostics(sites, report, zh) {
  const review = report?.status === 'review';
  if ((!review && report?.status !== 'blocked') || !sites?.length) return [];
  const imports = new Map(), dependencies = new Map();
  for (const issue of report.issues) {
    if (issue.kind === 'projection' && issue.mixed) continue;
    if (issue.kind === 'call' || issue.kind === 'component' || issue.kind === 'projection') imports.set(issue.import, issue);
    else dependencies.set(issue.namespace, issue);
  }
  const ranges = new Map();
  for (const site of sites) {
    const issue = dependencies.get(site.namespace) || imports.get(site.import);
    if (!issue || issue.namespace !== site.namespace ||
        (issue.local_id != null && issue.local_id !== site.local_id)) continue;
    const { file, line, col, end_line, end_col } = site;
    if (!file || !(line > 0 && col > 0 && end_col > 0)
      || !(end_line > line || (end_line === line && end_col > col))) continue;
    const key = JSON.stringify([file, line, col, end_line, end_col]);
    let range = ranges.get(key);
    if (!range) {
      range = { file, line, col, end_line, end_col, messages: new Set() };
      ranges.set(key, range);
    }
    range.messages.add(review ? projectionWarning(report, zh) : nativeIssueText(issue, zh));
  }
  return Array.from(ranges.values(), ({ messages, ...range }) => ({
    ...range, severity: review ? 'warning' : 'error', code: 'DEVICE', message: [...messages].join('\n'),
  }));
}

// mircc reports one-based Unicode scalar columns. CodeMirror indexes UTF-16.
export function editorOffset(text, col) {
  let offset = 0;
  for (const scalar of text) {
    if (!(col > 1)) break;
    offset += scalar.length;
    col -= 1;
  }
  return offset;
}
