// 宠物形象定义：状态机固定为 11 个大状态，内置 DeepSeek 形象与自定义形象共用同一套状态。

export const BUILTIN_SKIN_ID = 'deepseek';

// 固定状态列表（ID 与 main.js 中 behavior-* 类一一对应，顺序即设置页展示顺序）
export const SKIN_STATES = [
  { id: 'idle', label: '空闲', desc: '没有活跃对话，安静待机' },
  { id: 'working', label: '工作中', desc: '有至少一个活跃对话正在处理' },
  { id: 'thinking', label: '思考中', desc: '模型正在推理或规划下一步' },
  { id: 'coding', label: '写代码', desc: '正在编辑或写入代码文件' },
  { id: 'terminal', label: '执行命令', desc: '正在运行终端 / Shell 命令' },
  { id: 'researching', label: '查资料', desc: '正在读取文件或检索资料' },
  { id: 'busy', label: '忙碌', desc: '同时有 3 个及以上活跃对话' },
  { id: 'tool', label: '调用工具中', desc: '有对话正在调用其他工具' },
  { id: 'waiting', label: '等你回复', desc: '有对话正在等待用户输入' },
  { id: 'error', label: '出错了', desc: '任一对话处于错误状态' },
  { id: 'disconnected', label: '找不到 OpenCode', desc: '无法连接或尚未连接服务器' },
];

// 内置 DeepSeek 形象（动画素材来自 dsh-pet，详见 assets/skins/deepseek/NOTICE.txt）
export const BUILTIN_SKIN = {
  id: BUILTIN_SKIN_ID,
  name: 'DeepSeek 大肥鱼',
  builtin: true,
  description: '内置形象，使用 dsh-pet 的 DeepSeek 透明动画，按状态播放不同动作',
  preview: './assets/skins/deepseek/preview.png',
  assets: {
    idle: './assets/skins/deepseek/idle.webm',
    working: './assets/skins/deepseek/working.webm',
    thinking: './assets/skins/deepseek/thinking.webm',
    coding: './assets/skins/deepseek/coding.webm',
    terminal: './assets/skins/deepseek/terminal.webm',
    researching: './assets/skins/deepseek/researching.webm',
    busy: './assets/skins/deepseek/busy.webm',
    tool: './assets/skins/deepseek/tool.webm',
    waiting: './assets/skins/deepseek/waiting.webm',
    error: './assets/skins/deepseek/error.webm',
    disconnected: './assets/skins/deepseek/disconnected.webm',
  },
  // WebM 无法播放时的 GIF 动画回退（例如部分 Linux WebKitGTK 环境缺少 VP9 解码器）
  fallbackGifs: {
    idle: './assets/skins/deepseek/idle.gif',
    working: './assets/skins/deepseek/working.gif',
    thinking: './assets/skins/deepseek/thinking.gif',
    coding: './assets/skins/deepseek/coding.gif',
    terminal: './assets/skins/deepseek/terminal.gif',
    researching: './assets/skins/deepseek/researching.gif',
    busy: './assets/skins/deepseek/busy.gif',
    tool: './assets/skins/deepseek/tool.gif',
    waiting: './assets/skins/deepseek/waiting.gif',
    error: './assets/skins/deepseek/error.gif',
    disconnected: './assets/skins/deepseek/disconnected.gif',
  },
};

// 校验图片 data URL：仅接受本地内嵌的 PNG/JPEG/WebP/GIF base64 数据，拒绝外链与 SVG。
export function isSafeSkinImageDataUrl(value) {
  if (typeof value !== 'string') return false;
  const match = /^data:image\/(png|jpeg|jpg|webp|gif);base64,([A-Za-z0-9+/=]+)$/i.exec(value);
  return Boolean(match && match[2].length > 0 && match[2].length <= 8 * 1024 * 1024);
}

// 自定义形象某个状态要显示的图片：优先精确状态，其次空闲，再退回任意一张已上传图片。
export function skinImageForState(skin, state) {
  if (!skin || skin.builtin) return '';
  const images = skin.images || {};
  const valid = (value) => (isSafeSkinImageDataUrl(value) ? value : '');
  if (valid(images[state])) return images[state];
  if (valid(images.idle)) return images.idle;
  for (const { id } of SKIN_STATES) {
    if (valid(images[id])) return images[id];
  }
  return '';
}

export function customSkinPreview(skin) {
  return skinImageForState(skin, 'idle') || './assets/deepseek.webp';
}
