//! QuickJS 脚本运行时（面向 Postman 兼容语法）。
//!
//! 优先支持 Postman 沙箱：
//! - `pm.environment/globals/collectionVariables/variables` 的 set/get/has/unset/clear
//! - `pm.set/get`（`pm.variables` 的简写）、`postman.setEnvironmentVariable` 等旧版函数
//! - `pm.test` / `pm.expect`、`pm.response.{code,status,text,json(),headers,time}`
//! - `pm.request.{url,method,headers,body}`、`pm.info.*`
//!
//! Bruno 风格的 `bru.*` / `req.*` / `res.*` / `test` / `expect` 仍保留，
//! 历史脚本不会失效。每个阶段使用独立 Context，变量通过 JSON 进出。

use serde::{Deserialize, Serialize};
use serde_json::Value as J;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScriptTestResult {
    pub uid: String,
    pub status: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 脚本 `console.*` 产生的一条日志。`type` 取 log/info/warn/error/debug，
/// `args` 是保留结构的参数（对象/数组/Set/Map 等），供前端 DevTools 控制台渲染。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptConsoleLog {
    #[serde(rename = "type")]
    pub level: String,
    pub args: Vec<J>,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptOutcome {
    /// 脚本修改后的 request（UI 形状）
    pub request: Option<J>,
    /// `bru.setVar` / `req.setVar` 产生的变量
    pub vars: HashMap<String, String>,
    /// `bru.setEnvVar` 产生的环境变量
    pub env_vars: HashMap<String, String>,
    /// `req.setBody` 设置的请求体（优先于 body.<mode>）
    pub body_override: Option<String>,
    pub tests: Vec<ScriptTestResult>,
    pub logs: Vec<String>,
    /// 结构化控制台日志（与 `logs` 并存，`logs` 保留给既有脚本日志展示）
    pub console_logs: Vec<ScriptConsoleLog>,
    pub errors: Vec<String>,
}

const PRELUDE: &str = r#"
(function () {
  const input = globalThis.__INPUT__ || {};
  const vars = Object.assign({}, input.vars || {});
  const outVars = {};
  const envVars = {};
  const results = [];
  const logs = [];
  const consoleLogs = [];
  const errors = [];
  const fmt = (v) => { try { return typeof v === 'string' ? v : JSON.stringify(v); } catch (e) { return String(v); } };
  const deepEqual = (a, b) => {
    if (a === b) return true;
    if (typeof a !== typeof b) return false;
    if (a && b && typeof a === 'object') {
      const ka = Object.keys(a);
      const kb = Object.keys(b);
      if (ka.length !== kb.length) return false;
      return ka.every((k) => deepEqual(a[k], b[k]));
    }
    return false;
  };
  class Assertion {
    constructor(actual, negate) { this.actual = actual; this.negate = !!negate; }
    get to() { return this; }
    get be() { return this; }
    get been() { return this; }
    get is() { return this; }
    get that() { return this; }
    get have() { return this; }
    get has() { return this; }
    get and() { return this; }
    get not() { return new Assertion(this.actual, !this.negate); }
    _assert(cond, msg) {
      const ok = this.negate ? !cond : cond;
      if (!ok) throw new Error(msg);
      return this;
    }
    equal(v) { return this._assert(this.actual === v, 'expected ' + fmt(this.actual) + ' to equal ' + fmt(v)); }
    equals(v) { return this.equal(v); }
    eql(v) { return this._assert(deepEqual(this.actual, v), 'expected ' + fmt(this.actual) + ' to deeply equal ' + fmt(v)); }
    include(v) {
      let ok = false;
      if (typeof this.actual === 'string') ok = this.actual.indexOf(String(v)) !== -1;
      else if (Array.isArray(this.actual)) ok = this.actual.some((x) => deepEqual(x, v));
      else if (this.actual && typeof this.actual === 'object') {
        ok = (v && typeof v === 'object') ? Object.keys(v).every((k) => deepEqual(this.actual[k], v[k])) : (v in this.actual);
      }
      return this._assert(ok, 'expected ' + fmt(this.actual) + ' to include ' + fmt(v));
    }
    a(type) {
      const t = Array.isArray(this.actual) ? 'array' : (this.actual === null ? 'null' : typeof this.actual);
      return this._assert(t === String(type).toLowerCase(), 'expected type ' + t + ' to be ' + type);
    }
    an(type) { return this.a(type); }
    property(name, value) {
      const has = this.actual != null && Object.prototype.hasOwnProperty.call(this.actual, name);
      if (arguments.length > 1) return this._assert(has && deepEqual(this.actual[name], value), 'expected property ' + name + ' to equal ' + fmt(value));
      return this._assert(has, 'expected property ' + name);
    }
    lengthOf(n) {
      const len = this.actual != null ? this.actual.length : undefined;
      return this._assert(len === n, 'expected length ' + len + ' to be ' + n);
    }
    above(n) { return this._assert(this.actual > n, 'expected ' + this.actual + ' to be above ' + n); }
    least(n) { return this._assert(this.actual >= n, 'expected ' + this.actual + ' to be at least ' + n); }
    below(n) { return this._assert(this.actual < n, 'expected ' + this.actual + ' to be below ' + n); }
    most(n) { return this._assert(this.actual <= n, 'expected ' + this.actual + ' to be at most ' + n); }
    match(re) { return this._assert(re.test(String(this.actual)), 'expected ' + this.actual + ' to match ' + re); }
    get true() { return this._assert(this.actual === true, 'expected ' + fmt(this.actual) + ' to be true'); }
    get false() { return this._assert(this.actual === false, 'expected ' + fmt(this.actual) + ' to be false'); }
    get ok() { return this._assert(!!this.actual, 'expected ' + fmt(this.actual) + ' to be truthy'); }
    get null() { return this._assert(this.actual === null, 'expected ' + fmt(this.actual) + ' to be null'); }
    get undefined() { return this._assert(this.actual === undefined, 'expected ' + fmt(this.actual) + ' to be undefined'); }
    get empty() {
      const v = this.actual;
      const isEmpty = v == null || v.length === 0 || (typeof v === 'object' && Object.keys(v).length === 0);
      return this._assert(isEmpty, 'expected ' + fmt(v) + ' to be empty');
    }
    status(code) { return this.equal(code); }
    header(name, value) {
      const h = (res.getHeaders() || {});
      const key = Object.keys(h).find((x) => x.toLowerCase() === String(name).toLowerCase());
      const actual = key ? h[key] : undefined;
      if (arguments.length > 1) return this._assert(actual === value, 'expected header ' + name + ' to be ' + value + ', got ' + actual);
      return this._assert(actual !== undefined, 'expected header ' + name);
    }
  }
  globalThis.expect = (v) => new Assertion(v);
  globalThis.test = (name, fn) => {
    try {
      fn();
      results.push({ status: 'pass', description: String(name) });
    } catch (e) {
      results.push({ status: 'fail', description: String(name), error: (e && (e.message || e)) ? String(e.message || e) : 'failed' });
    }
  };
  // 控制台参数序列化：保留对象/数组结构，Set/Map/undefined/Function 用 __brunoType
  // 包装，与前端 Devtools Console 的 transformBrunoTypes 约定一致。
  const logArg = (v) => {
    const seen = new WeakSet();
    const walk = (x) => {
      if (x === undefined) return { __brunoType: 'undefined' };
      if (x === null) return null;
      const t = typeof x;
      if (t === 'string' || t === 'number' || t === 'boolean') return x;
      if (t === 'bigint') return String(x) + 'n';
      if (t === 'symbol') return String(x);
      if (t === 'function') return { __brunoType: 'Function', __brunoValue: String(x) };
      if (seen.has(x)) return '[Circular]';
      seen.add(x);
      if (x instanceof Error) {
        return { name: x.name, message: x.message, stack: x.stack };
      }
      if (x instanceof Date) { try { return x.toISOString(); } catch (e) { return String(x); } }
      if (x instanceof RegExp) return String(x);
      if (typeof Set !== 'undefined' && x instanceof Set) {
        return { __brunoType: 'Set', __brunoValue: Array.from(x).map(walk) };
      }
      if (typeof Map !== 'undefined' && x instanceof Map) {
        return { __brunoType: 'Map', __brunoValue: Array.from(x.entries()).map((entry) => [walk(entry[0]), walk(entry[1])]) };
      }
      if (Array.isArray(x)) return x.map(walk);
      const out = {};
      Object.keys(x).forEach((k) => {
        try { out[k] = walk(x[k]); } catch (e) { out[k] = String(x[k]); }
      });
      return out;
    };
    try { return walk(v); } catch (e) { return String(v); }
  };
  const pushConsole = (type, a) => {
    const text = a.map(fmt).join(' ');
    logs.push(type === 'warn' ? '[warn] ' + text : type === 'error' ? '[error] ' + text : text);
    consoleLogs.push({ type: type, args: a.map(logArg) });
  };
  globalThis.console = {
    log: (...a) => pushConsole('log', a),
    info: (...a) => pushConsole('info', a),
    warn: (...a) => pushConsole('warn', a),
    error: (...a) => pushConsole('error', a),
    debug: (...a) => pushConsole('debug', a),
  };
  const reqImpl = Object.assign({ url: '', method: 'GET', headers: [], body: null }, input.request || {});
  globalThis.bru = {
    getVar: (k) => vars[k],
    setVar: (k, v) => { vars[k] = v; outVars[k] = v; },
    hasVar: (k) => Object.prototype.hasOwnProperty.call(vars, k),
    deleteVar: (k) => { delete vars[k]; delete outVars[k]; },
    getEnvVar: (k) => envVars[k],
    setEnvVar: (k, v) => { envVars[k] = v; },
    interpolate: (s) => String(s).replace(/{{\s*([^}]+)\s*}}/g, (m, k) => (Object.prototype.hasOwnProperty.call(vars, k) ? vars[k] : m)),
    cwd: () => input.collectionPath || '',
    getProcessEnv: (k) => (input.processEnv || {})[k],
  };
  globalThis.req = {
    getUrl: () => reqImpl.url,
    setUrl: (v) => { reqImpl.url = String(v); },
    getMethod: () => reqImpl.method,
    setMethod: (v) => { reqImpl.method = String(v).toUpperCase(); },
    getHeaders: () => {
      const o = {};
      (reqImpl.headers || []).forEach((h) => { if (h.enabled !== false) o[h.name] = h.value; });
      return o;
    },
    setHeader: (name, value) => {
      const list = reqImpl.headers || (reqImpl.headers = []);
      const found = list.find((h) => String(h.name).toLowerCase() === String(name).toLowerCase());
      if (found) { found.value = String(value); found.enabled = true; }
      else list.push({ name: String(name), value: String(value), enabled: true });
    },
    getBody: () => {
      const b = reqImpl.body;
      if (!b) return input.rawBody || '';
      if (b.mode && b[b.mode] !== undefined) return b[b.mode];
      return input.rawBody || '';
    },
    setBody: (v) => {
      const text = typeof v === 'string' ? v : JSON.stringify(v);
      reqImpl.body = { mode: 'text', text: text };
      reqImpl.__bodyOverride = text;
    },
    getVar: (k) => vars[k],
    setVar: (k, v) => { vars[k] = v; outVars[k] = v; },
  };
  const resImpl = input.response || {};
  const bodyText = () => (typeof resImpl.bodyText === 'string' ? resImpl.bodyText : '');
  const bodyValue = () => {
    if (resImpl.data !== undefined && resImpl.data !== null) {
      if (typeof resImpl.data === 'object') return resImpl.data;
      try { return JSON.parse(String(resImpl.data)); } catch (e) { return resImpl.data; }
    }
    const t = bodyText();
    try { return JSON.parse(t); } catch (e) { return t; }
  };
  globalThis.res = {
    getStatus: () => resImpl.status,
    getStatusText: () => resImpl.statusText || '',
    getBody: bodyValue,
    getBodyText: bodyText,
    getHeaders: () => resImpl.headers || {},
    getHeader: (k) => {
      const h = resImpl.headers || {};
      const key = Object.keys(h).find((x) => x.toLowerCase() === String(k).toLowerCase());
      return key ? h[key] : undefined;
    },
    getResponseTime: () => resImpl.duration || 0,
    getSize: () => resImpl.size || 0,
  };
  // ---- Postman 兼容层 ----------------------------------------------------
  // 用户只需要写 pm.*；bru.*/req.*/res.* 仍保留，供历史脚本继续使用。
  const scopeVars = {
    environment: Object.assign({}, input.environmentVars || {}),
    globals: Object.assign({}, input.globalVars || {}),
    collection: Object.assign({}, input.collectionVars || {}),
    variables: Object.assign({}, vars),
  };
  const setScopeVar = (scope, key, value) => {
    const name = String(key);
    const text = typeof value === 'string' ? value : fmt(value);
    scopeVars[scope][name] = text;
    // 同时写进 vars/outVars：同一请求内的 {{name}} 与后续请求都能立即拿到。
    vars[name] = text;
    outVars[name] = text;
    if (scope === 'environment') envVars[name] = text;
    return text;
  };
  const getScopeVar = (scope, key) => {
    const name = String(key);
    if (Object.prototype.hasOwnProperty.call(scopeVars[scope], name)) return scopeVars[scope][name];
    return vars[name];
  };
  const makeScope = (scope) => ({
    set: (key, value) => setScopeVar(scope, key, value),
    get: (key) => getScopeVar(scope, key),
    has: (key) => {
      const name = String(key);
      return Object.prototype.hasOwnProperty.call(scopeVars[scope], name)
        || Object.prototype.hasOwnProperty.call(vars, name);
    },
    unset: (key) => {
      const name = String(key);
      delete scopeVars[scope][name];
      delete vars[name];
      delete outVars[name];
    },
    clear: () => { scopeVars[scope] = {}; },
    toJSON: () => Object.assign({}, scopeVars[scope]),
  });
  const makeHeaders = (all, get) => ({
    all: all,
    get: get,
    has: (name) => get(name) !== undefined,
    toJSON: () => {
      const o = {};
      all().forEach((h) => { o[h.key || h.name] = h.value; });
      return o;
    },
  });
  const resHeaderGet = (name) => {
    const h = resImpl.headers || {};
    const key = Object.keys(h).find((x) => x.toLowerCase() === String(name).toLowerCase());
    return key ? h[key] : undefined;
  };
  const pmResponse = {
    code: resImpl.status,
    status: resImpl.statusText || String(resImpl.status || ''),
    statusText: resImpl.statusText || '',
    // Postman 里 `pm.response.text()` / `.json()` 都是方法；`bodyText` 留成属性，
    // 给 Bruno 风格的 `res.getBodyText()` 之外再留一个直接读正文的口子。
    text: () => bodyText(),
    body: () => bodyText(),
    bodyText: bodyText(),
    time: resImpl.duration || 0,
    responseTime: resImpl.duration || 0,
    size: resImpl.size || 0,
    headers: makeHeaders(
      () => Object.keys(resImpl.headers || {}).map((key) => ({ key: key, value: resImpl.headers[key] })),
      resHeaderGet
    ),
    header: resHeaderGet,
    json: bodyValue,
    to: {
      have: {
        status: (code) => expect(resImpl.status).to.equal(code),
        header: function (name, value) {
          const actual = resHeaderGet(name);
          if (arguments.length > 1) expect(actual).to.equal(value);
          else expect(actual).to.not.equal(undefined);
        },
        body: (snippet) => expect(bodyText()).to.include(snippet),
        json: (value) => expect(bodyValue()).to.eql(value),
      },
    },
  };
  const requestInfo = input.requestInfo || {};
  const requestBodyText = () => {
    const b = reqImpl.body;
    if (!b) return '';
    if (b.mode && b[b.mode] !== undefined) return typeof b[b.mode] === 'string' ? b[b.mode] : JSON.stringify(b[b.mode]);
    return '';
  };
  const pmRequest = {
    url: {
      raw: reqImpl.url || '',
      toString: () => String(reqImpl.url || ''),
    },
    method: reqImpl.method || 'GET',
    headers: makeHeaders(
      () => (reqImpl.headers || []).filter((h) => h.enabled !== false).map((h) => ({ key: h.name, value: h.value })),
      (name) => {
        const h = (reqImpl.headers || []).find((x) => String(x.name).toLowerCase() === String(name).toLowerCase());
        return h ? h.value : undefined;
      }
    ),
    body: {
      mode: (reqImpl.body && reqImpl.body.mode) || 'none',
      raw: requestBodyText(),
      json: () => JSON.parse(requestBodyText()),
    },
  };
  globalThis.pm = {
    environment: makeScope('environment'),
    globals: makeScope('globals'),
    collectionVariables: makeScope('collection'),
    variables: makeScope('variables'),
    // 用户口语里的 pm.set(key, value)：等价于 pm.variables.set
    set: (key, value) => setScopeVar('variables', key, value),
    get: (key) => getScopeVar('variables', key),
    test: globalThis.test,
    expect: globalThis.expect,
    response: pmResponse,
    request: pmRequest,
    execution: { variables: makeScope('variables') },
    info: {
      requestName: requestInfo.name || '',
      requestId: requestInfo.uid || requestInfo.requestId || '',
      eventName: input.eventName || '',
      iteration: 1,
    },
  };
  // Postman 旧版全局函数（v1 语法）也一并兼容
  globalThis.postman = {
    setEnvironmentVariable: (k, v) => setScopeVar('environment', k, v),
    getEnvironmentVariable: (k) => getScopeVar('environment', k),
    setGlobalVariable: (k, v) => setScopeVar('globals', k, v),
    getGlobalVariable: (k) => getScopeVar('globals', k),
    setVariable: (k, v) => setScopeVar('variables', k, v),
    getVariable: (k) => getScopeVar('variables', k),
  };
  globalThis.__brs = {
    result: () => ({
      request: reqImpl,
      vars: outVars,
      envVars: envVars,
      results: results,
      logs: logs,
      consoleLogs: consoleLogs,
      errors: errors,
      bodyOverride: reqImpl.__bodyOverride || null,
    }),
    error: (e) => { errors.push(String(e)); },
  };
})();
"#;

fn json_to_js(value: &J) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".into())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn new_uid() -> String {
    crate::model::new_uid()
}

/// 执行一段用户脚本。`input` 会作为 `__INPUT__` 注入。
pub fn run_script(code: &str, input: &J) -> Result<ScriptOutcome, String> {
    if code.trim().is_empty() {
        return Ok(ScriptOutcome::default());
    }
    let runtime = rquickjs::Runtime::new().map_err(|e| format!("创建 JS 运行时失败：{e}"))?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    let context = rquickjs::Context::full(&runtime).map_err(|e| format!("创建 JS 上下文失败：{e}"))?;

    let wrapped = format!(
        "(function () {{\n try {{\n{code}\n }} catch (e) {{ __brs.error((e && ((e.message ? e.message + ' | ' : '') + (e.stack || String(e)))) || String(e)); }}\n}})();"
    );

    let output: String = context.with(|ctx| {
        ctx.eval::<(), _>(format!("globalThis.__INPUT__ = {};", json_to_js(input)))
            .map_err(|e| format!("注入脚本输入失败：{e}"))?;
        ctx.eval::<(), _>(PRELUDE)
            .map_err(|e| format!("JS 预置失败：{e}"))?;
        ctx.eval::<(), _>(wrapped)
            .map_err(|e| format!("脚本执行失败：{e}"))?;
        ctx.eval::<String, _>("JSON.stringify(__brs.result())")
            .map_err(|e| format!("读取脚本结果失败：{e}"))
    })?;

    let parsed: J = serde_json::from_str(&output).map_err(|e| format!("脚本结果不是 JSON：{e}"))?;
    let mut outcome = ScriptOutcome::default();
    outcome.request = parsed.get("request").cloned();
    outcome.body_override = parsed
        .get("bodyOverride")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    outcome.vars = string_map(parsed.get("vars"));
    outcome.env_vars = string_map(parsed.get("envVars"));
    outcome.logs = parsed
        .get("logs")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).map(|s| s.to_string()).collect())
        .unwrap_or_default();
    outcome.console_logs = parsed
        .get("consoleLogs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let level = item
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("log")
                        .to_string();
                    let args = item
                        .get("args")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    Some(ScriptConsoleLog { level, args })
                })
                .collect()
        })
        .unwrap_or_default();
    outcome.errors = parsed
        .get("errors")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).map(|s| s.to_string()).collect())
        .unwrap_or_default();
    outcome.tests = parsed
        .get("results")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    let description = r.get("description").and_then(|v| v.as_str())?.to_string();
                    let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("fail").to_string();
                    Some(ScriptTestResult {
                        uid: new_uid(),
                        status,
                        description,
                        error: r.get("error").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(outcome)
}

fn string_map(value: Option<&J>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(J::Object(map)) = value {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                out.insert(k.clone(), s.to_string());
            } else if v.is_number() || v.is_boolean() {
                out.insert(k.clone(), v.to_string());
            }
        }
    }
    out
}

/// 脚本错误转成一条失败测试，供 UI 的 Tests 页签展示（不静默吞掉）
pub fn error_result(prefix: &str, error: &str) -> ScriptTestResult {
    ScriptTestResult {
        uid: new_uid(),
        status: "fail".into(),
        description: prefix.to_string(),
        error: Some(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn before_request_can_mutate_request() {
        let input = serde_json::json!({
            "request": {
                "url": "http://old",
                "method": "GET",
                "headers": [{"name": "X-A", "value": "1", "enabled": true}],
                "body": {"mode": "json", "json": "{\"a\":1}"}
            },
            "vars": {"token": "t0"},
            "collectionPath": "C:/demo"
        });
        let code = r#"
            req.setUrl('http://new/' + bru.getVar('token'));
            req.setMethod('post');
            req.setHeader('X-B', '2');
            bru.setVar('token', 't1');
        "#;
        let out = run_script(code, &input).unwrap();
        let request = out.request.unwrap();
        assert_eq!(request["url"], "http://new/t0");
        assert_eq!(request["method"], "POST");
        assert_eq!(out.vars.get("token").map(String::as_str), Some("t1"));
        let headers = request["headers"].as_array().unwrap();
        assert!(headers.iter().any(|h| h["name"] == "X-B"));
    }

    #[test]
    fn tests_collect_pass_and_fail() {
        let input = serde_json::json!({
            "response": {"status": 200, "statusText": "OK", "bodyText": "{\"id\":\"abc\",\"n\":2}", "duration": 5},
            "vars": {}
        });
        let code = r#"
            test('status is 200', function () { expect(res.getStatus()).to.equal(200); });
            test('id is string', function () { expect(res.getBody().id).to.be.a('string'); });
            test('this fails', function () { expect(res.getBody().n).to.equal(3); });
            expect(res.getBody()).to.have.property('id');
            console.log('hello', 1);
        "#;
        let out = run_script(code, &input).unwrap();
        assert_eq!(out.tests.len(), 3);
        assert_eq!(out.tests.iter().filter(|t| t.status == "pass").count(), 2);
        assert_eq!(out.tests.iter().filter(|t| t.status == "fail").count(), 1);
        assert!(out.logs.iter().any(|l| l.contains("hello")));
    }

    #[test]
    fn postman_pm_api_is_supported() {
        let input = serde_json::json!({
            "request": {
                "url": "http://x.dev/a",
                "method": "POST",
                "headers": [{"name": "X-A", "value": "1", "enabled": true}],
                "body": {"mode": "json", "json": "{\"a\":1}"}
            },
            "response": {
                "status": 200,
                "statusText": "OK",
                "data": "{\"token\":\"abc\"}",
                "bodyText": "{\"token\":\"abc\"}",
                "headers": {"Content-Type": "application/json"},
                "duration": 7
            },
            "vars": {"base": "v0"},
            "environmentVars": {"base": "env0"},
            "collectionVars": {"coll": "c0"},
            "eventName": "test"
        });
        let code = r#"
            pm.environment.set('base', 'env1');
            pm.set('local', 1);
            pm.globals.set('g', 'g1');
            pm.test('status is 200', function () {
                pm.expect(pm.response.code).to.equal(200);
            });
            pm.test('token is abc', function () {
                pm.expect(pm.response.json().token).to.equal('abc');
            });
            pm.response.to.have.status(200);
            pm.expect(pm.environment.get('base')).to.equal('env1');
            pm.expect(pm.request.method).to.equal('POST');
        "#;
        let out = run_script(code, &input).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.vars.get("base").map(String::as_str), Some("env1"));
        assert_eq!(out.vars.get("local").map(String::as_str), Some("1"));
        assert_eq!(out.vars.get("g").map(String::as_str), Some("g1"));
        assert_eq!(out.env_vars.get("base").map(String::as_str), Some("env1"));
        assert_eq!(out.tests.len(), 2);
        assert!(out.tests.iter().all(|t| t.status == "pass"), "{:?}", out.tests);
    }

    #[test]
    fn script_error_is_reported_not_panicking() {
        let out = run_script("throw new Error('boom')", &serde_json::json!({})).unwrap();
        assert!(out.errors.iter().any(|e| e.contains("boom")), "{:?}", out.errors);
    }

    #[test]
    fn set_body_override_is_returned() {
        let input = serde_json::json!({"request": {"body": {"mode": "json", "json": "{}"}}});
        let out = run_script("req.setBody(JSON.stringify({x:1}))", &input).unwrap();
        assert_eq!(out.body_override.as_deref(), Some(r#"{"x":1}"#));
    }

    #[test]
    fn console_logs_keep_types_and_structure() {
        let input = serde_json::json!({});
        let code = r#"
            console.log('hello', 1, { a: 1, b: ['x'] });
            console.warn('careful');
            console.error('bad');
            console.debug('detail');
            console.info(new Set([1, 2]));
        "#;
        let out = run_script(code, &input).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.console_logs.len(), 5);
        assert_eq!(out.console_logs[0].level, "log");
        assert_eq!(out.console_logs[0].args[0], serde_json::json!("hello"));
        assert_eq!(out.console_logs[0].args[1], serde_json::json!(1));
        assert_eq!(out.console_logs[0].args[2]["a"], serde_json::json!(1));
        assert_eq!(out.console_logs[0].args[2]["b"][0], serde_json::json!("x"));
        assert_eq!(out.console_logs[1].level, "warn");
        assert_eq!(out.console_logs[2].level, "error");
        assert_eq!(out.console_logs[3].level, "debug");
        assert_eq!(out.console_logs[4].args[0]["__brunoType"], serde_json::json!("Set"));
        assert_eq!(out.console_logs[4].args[0]["__brunoValue"][0], serde_json::json!(1));
        // 旧的字符串日志保持兼容（Tests 页签等仍在用 scriptLogs）
        assert_eq!(out.logs.len(), 5);
        assert_eq!(out.logs[1], "[warn] careful");
    }
}
