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

export function deviceSummary(report, zh) {
  const { status, issues = [], bytes, limit } = report;
  switch (status) {
    case 'ready':
      return zh ? '包大小和原生调用检查通过' : 'Size and native calls checked';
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
