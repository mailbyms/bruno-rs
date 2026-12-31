/**
 * Bruno RS 界面中文化。
 *
 * 上游 Bruno 的绝大多数文案是硬编码在 JSX 里的英文字符串，直接逐个文件改写
 * 会波及大量组件和既有回归。这里在渲染层做一次轻量翻译：
 *   1. 精确短语优先；
 *   2. 未命中时按词翻译并去掉中文之间多余空格；
 *   3. 跳过代码编辑器、用户输入、脚本与源代码区域。
 *
 * 通过 localStorage.bruno-rs-lang = 'en' 可关闭（回归脚本用）。
 */

const PHRASES = {
  'Open Collection': '打开集合',
  'Import Collection': '导入集合',
  'Create Collection': '新建集合',
  'New collection': '新建集合',
  'Change Collection Version': '更改集合版本',
  'Share Collection': '分享集合',
  'Blank Collection': '空白集合',
  'Folder Name': '文件夹名称',
  'New Folder': '新建文件夹',
  'Add Item': '添加项',
  'Add Message': '添加消息',
  'Add Cookie': '添加 Cookie',
  'Save All': '全部保存',
  'Save and Close': '保存并关闭',
  'Close without saving': '不保存并关闭',
  "Don't Save": '不保存',
  'Unsaved changes': '未保存的更改',
  // 退出前未保存确认弹窗：整句被 <span>{count}</span> 拆成多个文本节点，
  // 前缀与量词后缀需分别命中短语，否则前缀保留英文、后缀只剩半句中文。
  'Do you want to save the changes you made to the following': '是否要保存对以下',
  'item?': '项所做的更改？',
  'items?': '项所做的更改？',
  'Inspect tab': '定位到标签页',
  'You have unsaved changes in': '以下项目有未保存的更改：',
  'Are you sure you want to delete': '确定要删除',
  'This permanently deletes': '此操作会永久删除',
  'Something went wrong': '出错了',
  'An error occurred!': '发生错误！',
  'Hold on..': '请稍候..',
  'Loading...': '加载中...',
  'Sending request...': '正在发送请求...',
  'Queued...': '排队中...',
  'Request cancelled': '请求已取消',
  // 保存成功后的 toast：逐词翻会剩 saved / successfully 两个英文词，
  // byWords 见连续英文就放弃，导致整句保持英文（用户看到的「保存后弹英文」）。
  'Request saved successfully': '请求已保存',
  'Changes saved successfully': '更改已保存',
  'Collection Settings saved successfully': '集合设置已保存',
  'Documentation saved successfully': '文档已保存',
  'Collection created!': '集合已创建',
  'Collection renamed!': '集合已重命名',
  'Collection removed from workspace': '集合已从工作区移除',
  'Collection added to workspace': '集合已添加到工作区',
  'Collection moved into workspace': '集合已移入工作区',
  'Collection is already opened': '集合已打开',
  'Collection version updated': '集合版本已更新',
  'Collection backup exported': '集合备份已导出',
  'Collection exported successfully': '集合已导出',
  'Copied to clipboard': '已复制到剪贴板',
  'Copied to clipboard!': '已复制到剪贴板',
  'Code copied to clipboard': '代码已复制到剪贴板',
  'Command copied to clipboard': '命令已复制到剪贴板',
  'Could not copy the code': '无法复制代码',
  'Cookie added successfully': 'Cookie 已添加',
  'Cookie deleted successfully': 'Cookie 已删除',
  'Cookie modified successfully': 'Cookie 已修改',
  'Domain cookies cleared successfully': '域名 Cookie 已清除',
  'All shortcuts have been reset to default': '所有快捷键已恢复默认',
  'Developer Mode enabled': '已启用开发者模式',
  'Loading': '加载中',
  'Cancel Execution': '取消执行',
  'Run Again': '再次运行',
  'Cancel': '取消',
  'Save': '保存',
  'Close': '关闭',
  'Delete': '删除',
  'Send': '发送',
  'Create': '创建',
  'Open': '打开',
  'Browse': '浏览',
  'Rename': '重命名',
  'Reset': '重置',
  'Copy': '复制',
  'Paste': '粘贴',
  'Cut': '剪切',
  'Undo': '撤销',
  'Redo': '重做',
  'Select All': '全选',
  'Remove': '移除',
  'Replace': '替换',
  'Replace all': '全部替换',
  'Apply': '应用',
  'Stop': '停止',
  'Back': '返回',
  'Next': '下一步',
  'Skip': '跳过',
  'Dismiss': '忽略',
  'Try Again': '重试',
  'Clear': '清除',
  'Search': '搜索',
  'Clear search': '清除搜索',
  'Global Search': '全局搜索',
  'Search environments...': '搜索环境...',
  'Environment name...': '环境名称...',
  'Environment Name': '环境名称',
  'New Environment Name': '新环境名称',
  'Create Environment': '新建环境',
  'Create environment': '新建环境',
  'Import Environment': '导入环境',
  'Import environment': '导入环境',
  'This is a collection file, not an environment file. Select a Postman environment file (*.postman_environment.json) or a Bruno environment file.':
    '这是集合文件，不是环境文件。请选择 Postman 环境文件（*.postman_environment.json）或 Bruno 环境文件。',
  'Export environment': '导出环境',
  'Copy Environment': '复制环境',
  'Active environment': '当前环境',
  'Activate environment': '激活环境',
  'No Environment': '无环境',
  'No Environments': '暂无环境',
  'No environments': '暂无环境',
  'No .env files': '暂无 .env 文件',
  'Create .env file': '创建 .env 文件',
  'Environments': '环境',
  'Variables': '变量',
  'Pre Request': '请求前脚本',
  'Post Response': '响应后脚本',
  'Tests': '测试',
  'Test passed': '测试通过',
  'Test failed': '测试失败',
  'No tests found': '未找到测试',
  'Runner': '运行器',
  'Run': '运行',
  'Recursive Run': '递归运行',
  'Collections': '集合',
  'Collection': '集合',
  'Requests': '请求',
  'Request': '请求',
  'Request Name': '请求名称',
  'Request URL': '请求地址',
  'Response': '响应',
  'Headers': '请求头',
  'Header': '请求头',
  'No headers': '无请求头',
  // 请求头面板的分组标题与展开按钮：纯游词表会拼出「Inherited & 运行时长请求头」
  // 「请求请求头 (0)」，必须给精确短语。
  'Request Headers': '请求头',
  'Inherited & Runtime Headers': '继承与运行时请求头',
  'Show Additional Headers': '显示额外请求头',
  'Hide Additional Headers': '隐藏额外请求头',
  // 继承头/运行时默认头的来源提示与说明
  'Automatically added at runtime': '运行时自动添加',
  'Automatically added at runtime. Required by HTTP, cannot be omitted': '运行时自动添加。HTTP 协议必需，不可省略',
  'Unnamed': '未命名',
  'Header name cannot contain spaces or newlines': '请求头名称不能包含空格或换行',
  'Query Params': '查询参数',
  'Query': '查询',
  'Body': '请求体',
  'No Body': '无请求体',
  'Raw': '原始',
  'Prettify': '格式化',
  'Params': '参数',
  'Path': '路径',
  'URL': 'URL',
  'Method': '方法',
  'Status': '状态',
  'Settings': '设置',
  'Preferences': '偏好设置',
  'General': '常规',
  'Advanced': '高级',
  'Advanced Settings': '高级设置',
  'Advanced options': '高级选项',
  'Default Location': '默认位置',
  'Appearance': '外观',
  'Display': '显示',
  'Theme': '主题',
  'Proxy': '代理',
  'Proxy Settings': '代理设置',
  'Proxy bypass': '代理绕过',
  'Proxy Bypass': '代理绕过',
  'Proxy authentication': '代理认证',
  'Network': '网络',
  'Security': '安全',
  'Certificates': '证书',
  'Client Certificates': '客户端证书',
  'Add Client Certificate': '添加客户端证书',
  'Remove certificate': '移除证书',
  'Keybindings': '快捷键',
  'Cache': '缓存',
  'Clear cache': '清除缓存',
  'System': '系统',
  'Notifications': '通知',
  'Documentation': '文档',
  'Docs': '文档',
  'Support': '支持',
  'Help': '帮助',
  'About': '关于',
  'Version': '版本',
  'Auth': '认证',
  'No Auth': '无认证',
  'Authentication': '认证',
  'API Key': 'API 密钥',
  'Token': '令牌',
  'Token Source': '令牌来源',
  'Token ID': '令牌 ID',
  'Header Prefix': '请求头前缀',
  'Refresh Token': '刷新令牌',
  'Refresh Token URL': '刷新令牌地址',
  'Callback URL': '回调地址',
  'Access Key ID': '访问密钥 ID',
  'Secret Access Key': '秘密访问密钥',
  'Session Token': '会话令牌',
  // OAuth2 面板（授权码 / 隐式 / 客户端凭证 / 密码凭证）
  'Authorization Code': '授权码',
  'Client Credentials': '客户端凭证',
  'Password Credentials': '密码凭证',
  'Implicit': '隐式授权',
  'Authorization URL': '授权地址',
  'Access Token URL': '访问令牌地址',
  'Client ID': '客户端 ID',
  'Client Secret': '客户端密钥',
  'Scope': '作用域',
  'State': '状态参数',
  'Access Token': '访问令牌',
  'ID Token': 'ID 令牌',
  'Expires In': '有效期',
  'Expired': '已过期',
  'Add Credentials to': '凭据添加位置',
  'Add token to': '令牌添加位置',
  'Add Token to': '令牌添加位置',
  'Automatically fetch token if not found': '找不到令牌时自动获取',
  'Auto fetch token': '自动获取令牌',
  'Use PKCE': '使用 PKCE',
  'Query Param Key': '查询参数名',
  'URL Query Key': 'URL 查询参数名',
  'Add Parameter': '添加参数',
  'Get Access Token': '获取访问令牌',
  'Clear Cache': '清除缓存',
  'Cancel Authorization': '取消授权',
  'Token fetched successfully!': '令牌获取成功！',
  'Token refreshed successfully!': '令牌刷新成功！',
  'Cleared cache successfully': '缓存已清除',
  'Authorization cancelled': '授权已取消',
  'Failed to cancel authorization': '取消授权失败',
  'No access token received from authorization server': '未从授权服务器收到访问令牌',
  'An error occurred while fetching token!': '获取令牌时出错！',
  'An error occurred while refreshing token!': '刷新令牌时出错！',
  'Error fetching token. Check network logs for more details.': '令牌获取失败，请查看网络日志。',
  'Profile Name': '配置文件名称',
  'Hostname': '主机名',
  'Host': '主机',
  'Port': '端口',
  'Domain': '域名',
  'Protocol': '协议',
  'Username': '用户名',
  'Password': '密码',
  'Name': '名称',
  'Value': '值',
  'Key': '键',
  'Type': '类型',
  'Description': '描述',
  'Location': '位置',
  'File': '文件',
  'File Name': '文件名',
  'File Info': '文件信息',
  'File Format': '文件格式',
  'Select File': '选择文件',
  'Choose file': '选择文件',
  'Remove file': '移除文件',
  'filename': '文件名',
  'Connect': '连接',
  'Disconnect': '断开',
  'Test connection': '测试连接',
  'Message': '消息',
  'Messages': '消息',
  'WebSocket': 'WebSocket',
  'gRPC': 'gRPC',
  'GraphQL': 'GraphQL',
  'Cookies': 'Cookie',
  'Secure': '安全',
  'HTTP Only': '仅限 HTTP',
  'Stack Trace': '堆栈跟踪',
  'Error Details': '错误详情',
  'Error': '错误',
  'Info': '信息',
  'Warning': '警告',
  'Success': '成功',
  'Danger': '危险',
  'Primary': '主要',
  'Secondary': '次要',
  'Ghost': '幽灵',
  'Small': '小',
  'Medium': '中',
  'Large': '大',
  'Extra Large': '超大',
  'Extra Small': '超小',
  'Outline': '描边',
  'Filled': '填充',
  'Base': '基础',
  'Code Editor': '代码编辑器',
  'Preview': '预览',
  'Overview': '概览',
  'Actions': '操作',
  'More actions': '更多操作',
  'Close Tab': '关闭标签页',
  'Close details panel': '关闭详情面板',
  'See error': '查看错误',
  'Show sidebar': '显示侧栏',
  'Hide sidebar': '隐藏侧栏',
  'Show devtools': '显示开发者工具',
  'Hide devtools': '隐藏开发者工具',
  'Developer Mode': '开发者模式',
  'Only enable Developer Mode for collections you trust.': '只对信任的集合启用开发者模式。',
  'Switch to Developer Mode': '切换到开发者模式',
  'Switch to': '切换到',
  'Create Workspace': '新建工作区',
  'Open workspace': '打开工作区',
  'Import workspace': '导入工作区',
  'Manage workspaces': '管理工作区',
  'Workspaces': '工作区',
  'Untitled Workspace': '未命名工作区',
  'Switched to': '已切换到',
  'Workspace opened successfully': '工作区打开成功',
  'Failed to open workspace': '打开工作区失败',
  'Failed to create workspace': '创建工作区失败',
  'Move into Workspace': '移入工作区',
  'Add To': '添加到',
  'Inherit': '继承',
  'Inherited': '继承',
  'From Collection Settings': '来自集合设置',
  'Not Set': '未设置',
  'Selected': '已选中',
  'All': '全部',
  'Source': '来源',
  'Match': '匹配',
  'Clear Timeline': '清空时间线',
  'Save as a secret variable': '保存为秘密变量',
  'Enter value': '输入值',
  'Select option': '选择选项',
  'Try Again': '重试',
  'Generate Code': '生成代码',
  'Generate Documentation': '生成文档',
  'URL Encoding': 'URL 编码',
  'Automatically encode query parameters in the URL': '自动对 URL 中的查询参数进行编码',
  'Automatically Follow Redirects': '自动跟随重定向',
  'Follow HTTP redirects automatically': '自动跟随 HTTP 重定向',
  'Max Redirects': '最大重定向次数',
  'Set a limit for the number of redirects to follow': '设置跟随重定向的次数上限',
  'Delay between requests (ms)': '请求间隔（毫秒）',
  'Copy route URL': '复制路由地址',
  'Delete Mock Response': '删除 Mock 响应',
  'Loading mock response...': '正在加载 Mock 响应...',
  'Mock server not found': '未找到 Mock 服务',
  'Checking for updates': '正在检查更新',
  'Go to Spec Updates': '查看 Spec 更新',
  'No updates from the spec': 'Spec 无更新',
  'Conflict': '冲突',
  'Open in tab': '在标签页中打开',
  'Update connection settings': '更新连接设置',
  'Upload Schema File': '上传 Schema 文件',
  'API spec': 'API 规范',
  'API Spec': 'API 规范',
  'OpenAPI': 'OpenAPI',
  'System Resources': '系统资源',
  'CPU Usage': 'CPU 占用',
  'Memory Usage': '内存占用',
  'Uptime': '运行时间',
  'Process ID': '进程 ID',
  'New Session': '新建会话',
  'History': '历史',
  'Generating...': '正在生成...',
  'Generate': '生成',
  'Stop generating': '停止生成',
  'Delete conversation': '删除对话',
  'No past conversations': '暂无历史对话',
  'AI Assistant': 'AI 助手',
  'Try asking:': '试着问：',
  'Apply': '应用',
  'Applied': '已应用',
  'Dismissed': '已忽略',
  'Cancelled': '已取消',
  'Change': '更改',
  'Edit': '编辑',
  'View': '查看',
  'File': '文件',
  'Name:': '名称：',
  'Path:': '路径：',
  'Size:': '大小：',
  'For example:': '例如：',
  'and': '和',
  'from': '从',
  'to': '到',
  'Raw': '原始',
  'Text': '文本',
  'text': '文本',
  'json': 'JSON',
  'xml': 'XML',
  'Selected': '已选中',
  'Active': '活动',
  'Skip': '跳过',
  'API Specs': 'API 规范',
  'Mock Servers': 'Mock 服务',
  'Dev Tools': '开发工具',
  'Vars': '变量',
  'Untitled': '未命名',
  'Beta': '测试版',
  'Metadata': '元数据',
  'Quick Actions': '快捷操作',
  'Add documentation to help your team work smoothly.': '添加文档，帮助团队高效协作。',
  'Setup instructions': '设置说明',
  'Key workflows': '关键流程',
  'Resources & FAQs': '资源与常见问题',
  'Project': '项目',

  // Devtools 底部面板（Console / Performance / Terminal）
  'Console': '控制台',
  'Network': '网络',
  'Performance': '性能',
  'Terminal': '终端',
  'Debug': '调试',
  'Close console': '关闭控制台',
  'No logs to display': '暂无日志',
  'Logs will appear here as your application runs': '应用运行时，日志将显示在此处',
  'Filter by Type': '按类型筛选',
  'Filter by Method': '按请求方法筛选',
  'Filter logs by type': '按类型筛选日志',
  'Filter requests by method': '按请求方法筛选',
  'Clear all logs': '清除所有日志',
  'Hide All': '全部隐藏',
  'Show All': '全部显示',
  'No errors': '暂无错误',
  'console.error() calls will appear here': 'console.error() 的调用将显示在此处',
  'Message:': '消息：',
  'File:': '文件：',
  'Line:': '行号：',
  'Timestamp:': '时间：',
  'Found a bug? Help us improve Bruno by reporting this error on GitHub.': '发现问题？欢迎在 GitHub 上报告此错误，帮助我们改进 Bruno。',
  'Report Issue on GitHub': '在 GitHub 上反馈问题',
  'Report this error on GitHub': '在 GitHub 上报告此错误',
  'Sessions': '会话',
  'New Terminal Session': '新建终端会话',
  'Loading sessions...': '正在加载会话...',
  'No active sessions': '暂无活动会话',
  'No terminal session selected': '未选择终端会话',
  'Open Console': '打开控制台',
  'Open Network': '打开网络',
  'Open Performance': '打开性能',
  'Open Terminal': '打开终端',
  'Shell': '终端类型',
  'Shell for new sessions': '新建会话使用的终端类型',
  'Total CPU usage': '总 CPU 使用率',
  'Current CPU usage': '当前 CPU 使用率',
  'Total memory usage': '总内存使用量',
  'Current memory usage': '当前内存使用量',
  'Process runtime': '进程运行时长',
  'Main process PID': '主进程 PID',
  'Process PID': '进程 PID',
  'View:': '视图：',
  'Cumulative (All Processes)': '累计（所有进程）',
  'Switch to vertical layout': '切换为竖向布局',

  // 顶部栏 / 侧栏 / 集合概览（UI 审计补齐）
  'Home': '主页',
  'Minimize': '最小化',
  'Maximize': '最大化',
  'Open Dev Tools': '打开开发者工具',
  'Change Theme': '切换主题',
  'Check all Notifications': '查看全部通知',
  'More actions': '更多操作',
  'Add new API Spec': '新建 API 规范',
  'No API Specs found.': '暂无 API 规范',
  // 集合为空的提示：逐词翻译会产出「无集合 found./yet」这类半中半英病句
  'No collections found.': '暂无集合',
  'No collections found': '暂无集合',
  'No collections yet': '暂无集合',
  'Create your first collection or open an existing one to get started.': '创建第一个集合，或打开已有集合开始使用。',
  'Collection.': '集合。',
  'You can include:': '可以包含：',
  'API Spec.': 'API 规范',
  'Create API Spec': '创建 API 规范',
  'Open API Spec': '打开 API 规范',
  'Connect to Git': '连接到 Git',
  'Update Git Remote': '更新 Git 远端',
  'Disconnect Git Remote': '断开 Git 远端',
  'Share': '分享',
  'Generate Docs': '生成文档',
  'Generate Documentation': '生成文档',
  'Collapse': '折叠',
  'Ignore': '忽略',
  'Reveal in File Explorer': '在文件资源管理器中显示',
  'Open in Terminal': '在终端中打开',
  'New App': '新建应用',
  'Sort A-Z': '按 A-Z 排序',
  'Switch to File Mode': '切换到文件模式',
  'Safe Mode': '安全模式',
  'Recommended': '推荐',
  'JavaScript Sandbox': 'JavaScript 沙箱',
  'JavaScript code is executed in a secure sandbox and cannot access your filesystem or execute system commands.': 'JavaScript 代码在安全沙箱中执行，无法访问文件系统或执行系统命令。',
  'Use only if you trust the authors of the collection': '仅在信任集合作者时使用',
  'JavaScript code has access to the filesystem, can execute system commands and access sensitive information.': 'JavaScript 代码可以访问文件系统、执行系统命令并读取敏感信息。',
  'Ready to get started?': '准备好开始了吗？',
  'Create your first environment to begin working with your collection.': '创建第一个环境，开始使用您的集合。',
  'Global': '全局',
  'global environment': '全局环境',
  'Assert': '断言',
  'Bulk Edit': '批量编辑',
  'Timeline': '时间线',
  'New Transient Request': '新建临时请求',
  // 动态复数的文本节点：{count} + " collection environment" + "s"
  'collection environment': '个集合环境',
  'collection environments': '个集合环境',
  'requests in collection': '个集合请求',
  'request in collection': '个集合请求',
  'in collection': '',
  'request': '个请求',
  'requests': '个请求',
  'change': '更改',

  // 集合文档默认内容（Markdown 渲染后被拆成多个文本节点）
  'Welcome to your collection documentation! This space is designed to help you document your API collection effectively.': '欢迎使用集合文档！在此记录 API 集合的相关信息，方便团队使用。',
  'Use this section to provide a high-level overview of your collection. You can describe:': '在此概述集合的整体情况，可以描述：',
  'The purpose of these API endpoints': '这些 API 端点的用途',
  'Key features and functionalities': '核心功能与特性',
  'Target audience or users': '目标受众或用户',
  'Best Practices': '最佳实践',
  'Keep documentation up to date': '及时更新文档',
  'Include request/response examples': '包含请求/响应示例',
  'Document error scenarios': '记录错误场景',
  'Add relevant links and references': '添加相关链接与参考资料',
  'This documentation supports Markdown formatting! You can use:': '本文档支持 Markdown 格式，可以使用：',
  'Bold': '粗体',
  'italic': '斜体',
  'code blocks': '代码块',
  'and syntax highlighting': '以及语法高亮',
  'Tables and lists': '表格与列表',
  'Links': '链接',
  'And more!': '以及更多！',

  // 集合设置各页
  'Add request headers that will be sent with every request in this collection.': '添加随此集合中每个请求一起发送的请求头。',
  'Configures authentication for the entire collection. This applies to all requests using the': '为整个集合配置认证，适用于所有使用',
  'option in the': '选项的请求（在',
  'tab.': '页签中设置）。',
  'Write pre and post-request scripts that will run before and after any request in this collection is sent.': '编写请求前后脚本，在集合中的任意请求发送前后运行。',
  'These tests will run any time a request in this collection is sent.': '此集合中的请求每次发送时都会运行这些测试。',
  'Expr': '表达式',
  'Proto file': 'Proto 文件',
  'Proto Files (': 'Proto 文件（',
  'added': '已添加',
  'No proto files added': '未添加 proto 文件',
  'Import Paths': '导入路径',
  'Import Paths (': '导入路径（',
  'No import paths added': '未添加导入路径',
  'Directory': '目录',
  'Presets': '预设',
  'Default Base URL': '默认基础 URL',
  'Pre-fills the URL field for new requests.': '为新请求的 URL 字段预填此值。',
  'Selected when this collection is shared and first opened.': '当此集合被分享并首次打开时选中。',
  'Set defaults for new requests and the environment this collection opens with.': '为新请求以及此集合打开时使用的环境设置默认值。',
  'Selected by default for new requests.': '默认选中，用于新建请求。',
  'selected by default for new requests.': '默认选中，用于新建请求。',
  'Client certificates': '客户端证书',
  'client certificates': '客户端证书',
  'No client certificates': '暂无客户端证书',

  // 偏好设置
  'Themes': '主题',
  'Light': '浅色',
  'Dark': '深色',
  'Light Theme': '浅色主题',
  'Dark Theme': '深色主题',
  'Light themes': '浅色主题',
  'Dark themes': '深色主题',
  'VS Code Light': 'VS Code Light',
  'VS Code Dark': 'VS Code Dark',
  'Light Monochrome': '浅色单色',
  'Light Pastel': '浅色柔和',
  'Dark Monochrome': '深色单色',
  'Dark Pastel': '深色柔和',
  'SSL/TLS Certificate Verification': 'SSL/TLS 证书验证',
  'Use Custom CA Certificate': '使用自定义 CA 证书',
  'Keep Default CA Certificates': '保留默认 CA 证书',
  'Cookies & Authorization': 'Cookie 与授权',
  'Store Cookies automatically': '自动保存 Cookie',
  'Send Cookies automatically': '自动发送 Cookie',
  'Use System Browser for OAuth2 Authorization': '使用系统浏览器进行 OAuth2 授权',
  'Auto Save': '自动保存',
  'Enable Auto Save': '启用自动保存',
  'Auto Save Delay (ms)': '自动保存延迟（毫秒）',
  'Used as the default location for new workspaces and collections': '用作新工作区和集合的默认位置',
  'Click to browse for default location': '点击选择默认位置',
  'Code Editor Font': '代码编辑器字体',
  'Font Size': '字体大小',
  'Interface Zoom': '界面缩放',
  'Mode': '模式',
  'Off': '关闭',
  'Custom': '自定义',
  'System Proxy': '系统代理',
  'Show password': '显示密码',
  'Hide password': '隐藏密码',
  'Separate hosts with commas. Wildcards are supported.': '用逗号分隔主机，支持通配符。',
  'Add client certificates to be used for specific domains.': '添加用于特定域名的客户端证书。',
  'Certificates added here are sent automatically with requests to their matching domains.': '此处添加的证书会在请求匹配域名时自动发送。',
  'Command': '命令',
  'Keybinding': '快捷键',
  'Tabs': '标签页',
  'Close All Tabs': '关闭全部标签页',
  'Save All Tabs': '保存全部标签页',
  'Reopen Last Closed Tab': '重新打开最近关闭的标签页',
  'Switch to Tab at Position': '切换到指定位置的标签页',
  'Switch to Last Tab': '切换到最后一个标签页',
  'Switch to Previous Tab': '切换到上一个标签页',
  'Switch to Next Tab': '切换到下一个标签页',
  'Move Tab Left': '向左移动标签页',
  'Move Tab Right': '向右移动标签页',
  'Sidebar': '侧栏',
  'Search Sidebar': '搜索侧栏',
  'Copy Item': '复制项目',
  'Paste Item': '粘贴项目',
  'Clone Item': '克隆项目',
  'Rename Item': '重命名项目',
  'Collapse Sidebar': '折叠侧栏',
  'Change Orientation': '更改排列方向',
  'Trigger Autocomplete': '触发自动补全',
  'Zoom In': '放大',
  'Zoom Out': '缩小',
  'Reset Zoom': '重置缩放',
  'Developer Tool': '开发者工具',
  'Editor': '编辑器',
  'Requests': '请求',
  'Collections & Environment': '集合与环境',
  'Others': '其他',
  'Configuration': '配置',
  'Autocomplete': '自动补全',
  'AI Features': 'AI 功能',
  'AI preferences': 'AI 偏好设置',
  'Loads your workspace faster by caching opened collections. Bruno refreshes the cache when your collection changes. Clearing it won\'t affect your original files.': '缓存已打开的集合可加快工作区加载。集合变化时 Bruno 会刷新缓存，清除缓存不会影响原始文件。',
  'Reuses TLS sessions and connections across requests for faster handshakes. Disable to create a fresh connection for every request.': '跨请求复用 TLS 会话与连接以加快握手。禁用后每个请求都会建立新连接。',
  'Generate scripts, tests, and documentation directly from the request tab. Includes contextual chat, scripting autocomplete, and support for OpenAI, Anthropic, and OpenAI-compatible providers using your own API key, or GitHub Copilot with your GitHub account.': '在请求页签中直接生成脚本、测试和文档，包含上下文对话、脚本自动补全，并支持使用自有 API 密钥的 OpenAI、Anthropic 及兼容 OpenAI 的提供商，或使用 GitHub 账号登录 GitHub Copilot。',
  'View docs': '查看文档',
  'Speeds up how quickly your collections open by keeping a local cache on disk. Turn it on or clear it anytime from the Cache settings.': '在本地磁盘保留缓存，加快集合打开速度。可在缓存设置中随时开启或清除。',
  'Go to Cache settings': '前往缓存设置',
  'Sign requests with the Akamai EdgeGrid authentication scheme. Select it from the Auth type dropdown on any request, folder, or collection.': '使用 Akamai EdgeGrid 认证方案对请求签名。可在任意请求、文件夹或集合的认证类型下拉框中选择。',
  'gRPC Scripting': 'gRPC 脚本',
  'Write scripts for gRPC requests. Inspect messages, metadata, and status across the call lifecycle.': '为 gRPC 请求编写脚本，在调用生命周期中查看消息、元数据与状态。',

  // 侧栏底部面板 / Cookie / 网络
  'No mock servers yet.': '暂无 Mock 服务',
  'Create Mock Server': '新建 Mock 服务端',
  'Create Mock server': '新建 Mock 服务端',
  'Create mock server': '新建 Mock 服务端',
  'Use the + button to create one.': '点击 + 按钮创建',
  'No cookies found': '暂无 Cookie',
  'Add cookies to get started': '添加 Cookie 开始使用',
  'Requests will appear here as you make API calls': '发送 API 请求后，请求将显示在此处',
  'Manage Workspace': '管理工作区',

  // 默认位置扫描（集合目录改名/换盘后把已有集合重新收录进工作区）
  'Scan & Add': '扫描并添加',
  'Scanning...': '扫描中...',
  'Set a default location first': '请先设置默认位置',
  'No collections found in this folder': '该目录下没有找到集合',
  'None of the collections in this folder could be opened': '该目录下的集合都无法打开',
  'Remove Collection': '移除集合',
  'Show in folder': '在文件夹中显示',
  'Remove from workspace': '从工作区移除',
  'Collection or workspace not found': '找不到该集合或工作区',
  'Only the workspace entry will be removed; nothing is deleted.': '只会移除工作区记录，不会删除任何文件。',

  // 移除集合确认弹窗（RemoveCollections）
  'Are you sure you want to close the following collection in Bruno?': '确定要关闭 Bruno 中的以下集合吗？',
  'It will still be available in the filesystem at the above location and can be re-opened later.':
    '文件仍保留在上面的位置，稍后可以重新打开。',
  'They will still be available in the filesystem at the above location and can be re-opened later.':
    '文件仍保留在上面的位置，稍后可以重新打开。',
  'Collection not found': '找不到集合',
  'Collections removed from workspace': '集合已从工作区移除',

  // 关闭 / 移除工作区确认弹窗（CloseWorkspace / DeleteWorkspace）
  'Are you sure you want to close workspace': '确定要关闭工作区',
  'Are you sure you want to remove workspace': '确定要移除工作区',
  'It will still be available in the file system at the above location and can be re-opened later.':
    '文件仍保留在上面的位置，稍后可以重新打开。',
  'The workspace will still be available in the file system and can be re-opened later.':
    '工作区的文件仍保留在磁盘上，稍后可以重新打开。',
  'Are you sure you want to delete the following API Spec?': '确定要删除以下 API 规范吗？',
  'Are you sure you want to remove the following API Spec from this workspace?': '确定要从当前工作区移除以下 API 规范吗？',

  // 未保存草稿确认弹窗（ConfirmCollectionCloseDrafts）
  'Save and Remove': '保存并移除',
  'Remove without saving': '不保存并移除',
  'Discard All and Remove': '放弃全部并移除',
  'Save All and Remove': '全部保存并移除',
  'Please save or discard transient requests first': '请先保存或放弃临时请求',
  'Failed to save drafts!': '保存草稿失败！',
  'These requests need to be saved individually before closing the collection.':
    '这些请求需要在关闭集合前逐个保存。',
  'with unsaved changes will also be saved.': '有未保存更改，也会一并保存。',
  'item.': '项。',
  'items.': '项。',
  'Folder is missing': '文件夹不存在',

  // 工作区 / 概览页集合操作的 toast
  'Failed to remove the collection from the workspace': '从工作区移除集合失败',
  'An error occurred while removing the collection': '移除集合时出错',
  'Error opening the folder': '打开文件夹失败',
  'Cannot rename collections that are not cloned yet': '未克隆的集合不能重命名',
  'Please clone this collection first before sharing it': '分享前请先克隆该集合',
  'Cannot connect a Git remote to a collection that is not present locally': '本地不存在的集合无法连接 Git 远端',
  'Git URL copied': 'Git 地址已复制',
  'Failed to copy URL': '复制地址失败',

  // 「是 / 否」只在明确的二元选项里才这么翻，别让 no 在句子里变成「否」
  'Yes': '是',
  'No': '否'
};

// 未命中短语时按词翻译，保留 GET / JSON / URL 等技术词。
const WORDS = {
  name: '名称', value: '值', location: '位置', username: '用户名', password: '密码',
  description: '描述', type: '类型', key: '键', headers: '请求头', header: '请求头',
  body: '请求体', params: '参数', folder: '文件夹', collection: '集合', collections: '集合',
  request: '请求', requests: '请求', response: '响应', environment: '环境', environments: '环境',
  workspace: '工作区', workspaces: '工作区', save: '保存', cancel: '取消', delete: '删除',
  close: '关闭', open: '打开', create: '新建', add: '添加', remove: '移除', edit: '编辑',
  copy: '复制', paste: '粘贴', cut: '剪切', search: '搜索', settings: '设置',
  preferences: '偏好设置', help: '帮助', run: '运行', send: '发送', stop: '停止',
  reset: '重置', refresh: '刷新', clear: '清除', import: '导入', export: '导出',
  clone: '克隆', connect: '连接', disconnect: '断开', test: '测试', tests: '测试',
  script: '脚本', scripts: '脚本', preview: '预览', overview: '概览', history: '历史',
  variables: '变量', variable: '变量', token: '令牌', timeout: '超时', proxy: '代理',
  auth: '认证', authentication: '认证', branch: '分支', commit: '提交', remote: '远端',
  sync: '同步', runner: '运行器', code: '代码', message: '消息', messages: '消息',
  server: '服务端', client: '客户端', host: '主机', port: '端口', domain: '域名',
  path: '路径', protocol: '协议', method: '方法', status: '状态', size: '大小',
  duration: '耗时', docs: '文档',   documentation: '文档', support: '支持', about: '关于',
  or: '或',
  version: '版本', repository: '仓库', loading: '加载中', success: '成功', error: '错误',
  // 注意：no 不能翻成「否」，否则 "No logs to display" 会变成「否logs to 显示」；
  // 「否」只用于 PHRASES 里明确的 Yes/No 二元选项。
  warning: '警告', info: '信息', yes: '是', no: '无', all: '全部', none: '无',
  default: '默认', advanced: '高级', basic: '基础', general: '常规', security: '安全',
  network: '网络', appearance: '外观', display: '显示', theme: '主题', language: '语言',
  cache: '缓存', model: '模型', models: '模型', certificate: '证书', file: '文件',
  files: '文件', format: '格式', selected: '已选中', optional: '可选', required: '必填',
  example: '示例', examples: '示例', confirm: '确认', unsaved: '未保存的', changes: '更改',
  item: '项', items: '项', folders: '文件夹', saved: '已保存',
  permanently: '永久', deletes: '删除', existing: '已有', current: '当前', active: '活动',
  disabled: '已禁用', enabled: '已启用', new: '新建', folder: '文件夹',
  console: '控制台', terminal: '终端', performance: '性能', debug: '调试',
  log: '日志', logs: '日志', warn: '警告', session: '会话', sessions: '会话',
  usage: '使用率', runtime: '运行时长', memory: '内存', filter: '筛选', filters: '筛选'
};

const ATTRS = ['placeholder', 'title', 'aria-label', 'alt'];
// `.ProseMirror`（富文本文档编辑器）里的文本是文档内容而非界面文案：
// 预览态 contenteditable="false" 不在上面的跳过范围内，一旦把占位文档/用户文档
// 的文本节点直接改写（例如 79 字符的英文占位文案缩成 33 字符中文），ProseMirror
// 认为的文档长度与 DOM 文本节点长度就不再一致，点击空白区域同步选区时
// Selection.extend 会抛出 IndexSizeError（offset 超出文本节点长度）。
// `.xterm`（内嵌终端输出）与 `.log-message`（DevTools 控制台日志）是运行期数据，
// 逐词翻译会改写命令输出/脚本日志内容，必须跳过。
const SKIP_SELECTOR = '[data-no-translate], [contenteditable="true"], .ProseMirror, .cm-editor, .CodeMirror, .monaco-editor, .xterm, .log-message, pre, code, textarea, script, style';

const sourceOf = new WeakMap(); // node -> 原文
const translatedOf = new WeakMap(); // node -> 译文（文本节点）或 Map<attr, 译文>
let mutating = false;

const attrState = (el, attr) => {
  let state = translatedOf.get(el);
  if (!state || !(state instanceof Map)) {
    state = new Map();
    translatedOf.set(el, state);
  }
  return state.get(attr);
};

const setAttrState = (el, attr, source, translated) => {
  let state = translatedOf.get(el);
  if (!state || !(state instanceof Map)) {
    state = new Map();
    translatedOf.set(el, state);
  }
  state.set(attr, { source, translated });
  sourceOf.set(el, source);
};

const shouldSkip = (node) => {
  const el = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
  return !el || Boolean(el.closest(SKIP_SELECTOR));
};

function byWords(text) {
  let hit = false;
  // 词夹在「字母.字母」中间时属于域名片段（token.sensenova.cn），不能翻。
  const inDomain = (whole, offset, word) => {
    const before = whole[offset - 1];
    const after = whole[offset + word.length];
    const dotBefore = before === '.' && /[A-Za-z0-9]/.test(whole[offset - 2] || '');
    const dotAfter = after === '.' && /[A-Za-z0-9]/.test(whole[offset + word.length + 1] || '');
    return dotBefore || dotAfter;
  };
  const out = text.replace(/[A-Za-z][A-Za-z'-]*/g, (word, offset, whole) => {
    if (inDomain(whole, offset, word)) return word;
    const zh = WORDS[word.toLowerCase()];
    if (!zh) return word;
    hit = true;
    return zh;
  });
  if (!hit) return text;
  // 剩余两个以上连续英文词，说明这句话根本没在词表里（历史上有「否logs to 显示」）。
  // 逐词硬翻只会产出半中半英的病句，宁可保留原文并要求补 PHRASES 精确短语。
  if (/\b[A-Za-z]+\s+[A-Za-z]+\b/.test(out)) return text;
  return out.replace(/([\u4e00-\u9fa5])\s+([\u4e00-\u9fa5])/g, '$1$2');
}

// 带数量的整句（JSX 常把数字和文字放在同一个文本节点里）
const COUNT_PATTERNS = [
  [/^(\d+)\s+requests?\s+in\s+collection$/, '$1 个集合请求'],
  [/^(\d+)\s+collection\s+environments?$/, '$1 个集合环境'],
  [/^(\d+)\s+global\s+environments?$/, '$1 个全局环境'],
  // 请求头面板底部按钮带数量（`Show Additional Headers (5)`）
  [/^(Show|Hide) Additional Headers \((\d+)\)$/, (match, action, count) => `${action === 'Show' ? '显示' : '隐藏'}额外请求头 (${count})`],
  // 继承头的来源提示：`Open headers in collection “Demo”`（引号是中文弯引号）
  [/^Open headers in (collection|folder) “(.+)”$/, (match, kind, name) => `打开${kind === 'folder' ? '文件夹' : '集合'}“${name}”的请求头`],
  // 默认位置扫描结果（单复数由调用方拼好）
  [/^Added (\d+) collections?$/, '$1 个集合已添加'],
  [/^Added (\d+) collections?, (\d+) could not be opened$/, '$1 个集合已添加，$2 个无法打开'],
  // 移除集合确认（带数量）
  [/^Are you sure you want to close all (\d+) collections from this workspace\?$/, (match, n) => `确定要从当前工作区移除这 ${n} 个集合吗？`],
  [/^(\d+) Collections? removed from workspace$/, '$1 个集合已从工作区移除'],
  [/^Failed to remove: (.+)$/, '移除失败：$1'],
  [/^Error removing collection (.+)$/, '移除集合 $1 失败'],
  [/^Removed "(.+)" from the workspace$/, '已将“$1”从工作区移除'],
  [/^Collection "(.+)" could not be opened$/, '集合“$1”无法打开'],
  [/^Collection "(.+)" needs to be cloned first$/, '集合“$1”需要先克隆'],
  [/^Collection "(.+)" does not exist on disk$/, '磁盘上不存在集合“$1”'],
  // 未保存草稿确认弹窗里的动态行
  [/^Saved Requests? \((\d+)\)$/, '已保存的请求（$1）'],
  [/^Transient Requests? \((\d+)\)$/, '临时请求（$1）'],
  [/^Other Changes \((\d+)\)$/, '其他更改（$1）'],
  [/^\.\.\.(\d+) additional requests? not shown$/, '……另有 $1 个请求未显示'],
  [/^(\d+) folders?$/, '$1 个文件夹'],
  [/^(\d+) collections?$/, '$1 个集合']
];

// 域名 / IPv4（可带端口）/ 以斜杠开头的 URL 路径：这些是数据，不是界面文案
const HOST_RE = /^(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z]{2,}(?::\d{1,5})?$/;
const IP_RE = /^\d{1,3}(?:\.\d{1,3}){3}(?::\d{1,5})?$/;
const URL_PATH_RE = /^\/\S*$/;

// HTTP 方法是枚举值，不是界面文案：响应头 access-control-allow-methods 的值
// 「GET, POST, PUT, DELETE, PATCH, OPTIONS」曾被逐词翻成「…, 删除, …」。
const HTTP_METHOD_RE = /^(?:GET|POST|PUT|DELETE|PATCH|OPTIONS|HEAD|TRACE|CONNECT)$/;
const METHOD_LIST_RE = /^[A-Z]+(?:\s*,\s*[A-Z]+)+$/;

export function translateString(text) {
  if (typeof text !== 'string') return text;
  const trimmed = text.trim();
  if (!trimmed || !/[A-Za-z]/.test(trimmed)) return text;
  // 文件名/路径不是界面文案；逐词翻译会把 PHMECS.postman_collection.json
  // 变成 PHMECS.postman_集合.json，让用户误以为选错了文件。
  if (/^[^\s/\\]+\.(json|ya?ml|bru|txt|log|csv|xml|pdf)$/i.test(trimmed)) return text;
  // 域名 / IP / URL 路径是用户数据：网络面板的域名列 `token.sensenova.cn`
  // 曾被逐词翻成「令牌.sensenova.cn」，路径里的 /session 同理。
  if (HOST_RE.test(trimmed) || IP_RE.test(trimmed) || URL_PATH_RE.test(trimmed)) return text;
  // HTTP 方法名 / 方法列表：枚举值不翻（DELETE 会被词表翻成「删除」）
  if (HTTP_METHOD_RE.test(trimmed) || METHOD_LIST_RE.test(trimmed)) return text;
  // 集合路径（`C:/opt/bruno-rs/collection`）会被翻成「…/集合」，用户会以为路径变了。
  // 不含空格且出现路径分隔符的整串一律当数据。
  if (!/\s/.test(trimmed) && /[\\/]/.test(trimmed)) return text;
  for (const [re, replacement] of COUNT_PATTERNS) {
    if (re.test(trimmed)) return text.replace(trimmed, trimmed.replace(re, replacement));
  }
  if (Object.prototype.hasOwnProperty.call(PHRASES, trimmed)) return text.replace(trimmed, PHRASES[trimmed]);
  if (trimmed.length > 140 || /https?:\/\//.test(trimmed) || /[{}]/.test(trimmed)) return text;
  const translated = byWords(trimmed);
  return translated === trimmed ? text : text.replace(trimmed, translated);
}

function setNodeValue(node, value) {
  mutating = true;
  try {
    node.nodeValue = value;
  } finally {
    mutating = false;
  }
}

function handleTextNode(node) {
  if (shouldSkip(node)) return;
  const current = node.nodeValue;
  if (!current) return;
  // React 把 "{n} collection environment{s}" 拆成三个文本节点，
  // 短语表翻完前一段后，单独的复数 s 会留在中文后面（「0 集合环境s」）。
  // 只在紧邻前一个文本节点已是中文时吞掉它；性能面板的 "0s" 不受影响。
  if (current === 's' && node.previousSibling?.nodeType === Node.TEXT_NODE) {
    const prev = node.previousSibling.nodeValue || '';
    if (/[\u4e00-\u9fa5]$/.test(prev)) {
      sourceOf.set(node, 's');
      translatedOf.set(node, '');
      setNodeValue(node, '');
      return;
    }
  }
  if (!/[A-Za-z]/.test(current)) return;

  // 「{n} request(s) in collection」会被 React 拆成 "9 " + "request" + "s" + " in collection"，
  // 只有紧跟数字时才是量词（个请求）；时间线徽标里的 request 是名词，必须翻成「请求」。
  if (/^requests?$/i.test(current)) {
    const prevText = node.previousSibling?.nodeType === Node.TEXT_NODE
      ? node.previousSibling.nodeValue || ''
      : '';
    if (!/\d\s*$/.test(prevText)) {
      sourceOf.set(node, current);
      translatedOf.set(node, '请求');
      setNodeValue(node, '请求');
      return;
    }
  }

  if (translatedOf.get(node) === current) return; // 自己刚写入的，忽略
  // React 会复用文本节点：选中认证方式后它把这里从 "No Auth" 改成 "Basic Auth"。
  // 若沿用 sourceOf 里的旧原文，就会把刚更新的内容又写回「无认证」。
  // 当前 DOM 内容与上次写入的译文不同，说明这是 React 的新一轮渲染，必须以它为准。
  const source = current;
  const translated = translateString(source);
  if (translated === source) {
    sourceOf.set(node, source);
    translatedOf.delete(node);
    return;
  }

  sourceOf.set(node, source);
  translatedOf.set(node, translated);
  setNodeValue(node, translated);
}

function handleElement(el) {
  if (shouldSkip(el)) return;
  ATTRS.forEach((attr) => {
    const current = el.getAttribute(attr);
    if (!current || !/[A-Za-z]/.test(current)) return;
    const state = attrState(el, attr);
    if (state?.translated === current) return; // 自己刚写入的，忽略
    // 同文本节点：React 写入新属性值时，不能拿缓存里的旧原文把它覆盖回去。
    const source = current;
    const translated = translateString(source);
    if (translated === source) {
      setAttrState(el, attr, source, translated);
      return;
    }
    setAttrState(el, attr, source, translated);
    mutating = true;
    try {
      el.setAttribute(attr, translated);
    } finally {
      mutating = false;
    }
  });
}

function walk(root) {
  if (mutating || shouldSkip(root)) return;
  // TreeWalker 从 root 的第一个子节点开始，root 自身的 title/placeholder 会被漏掉。
  // 动态插入的按钮（如集合头部的 More actions）正是这样漏译的。
  if (root.nodeType === Node.ELEMENT_NODE) handleElement(root);
  const iterator = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, null);
  let node;
  while ((node = iterator.nextNode())) {
    if (node.nodeType === Node.TEXT_NODE) handleTextNode(node);
    else handleElement(node);
  }
}

export function initDomTranslation() {
  if (typeof window === 'undefined' || !document?.body) return;
  if (localStorage.getItem('bruno-rs-lang') === 'en') return;

  walk(document.body);
  const observer = new MutationObserver((records) => {
    if (mutating) return;
    records.forEach((record) => {
      if (record.type === 'characterData') handleTextNode(record.target);
      else if (record.type === 'childList') {
        record.addedNodes.forEach((node) => {
          if (node.nodeType === Node.TEXT_NODE) handleTextNode(node);
          else if (node.nodeType === Node.ELEMENT_NODE) walk(node);
        });
      } else if (record.type === 'attributes' && ATTRS.includes(record.attributeName)) {
        handleElement(record.target);
      }
    });
  });
  observer.observe(document.body, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: ATTRS
  });
  return () => observer.disconnect();
}
