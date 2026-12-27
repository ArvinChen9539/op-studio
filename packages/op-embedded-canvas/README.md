# OpenPencil 直接画布

同一个 Rust 编辑器支持多个入口。千问办公使用 QWAPP 的主视图，WorkBuddy 通过 MCP Apps 的 open_canvas 显示内嵌编辑器，独立 HTML 适合本地预览与交付。三者都捆绑 WebAssembly、字体和核心图标库，无需安装 OpenPencil 桌面客户端。

## 构建

开发机使用 Node.js 22.12+、npm、zip、unzip 和项目指定的 Rust 工具链。按仓库的 gitlink 版本准备子模块。wasm-bindgen CLI 版本须和 Cargo.lock 一致。以下命令从仓库根目录开始，输出到包的 dist 目录。

```sh
cargo build -p op-host-web --features portable-editor --target wasm32-unknown-unknown --release --config 'profile.release.opt-level="z"' --locked
cd packages/op-embedded-canvas
npm install --no-audit --no-fund
wasm-bindgen --target web --out-dir dist/wasm "${CARGO_TARGET_DIR:-../../target}/wasm32-unknown-unknown/release/op_host_web.wasm"
wasm-opt --enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int -Oz dist/wasm/op_host_web_bg.wasm -o dist/wasm/opt.wasm
cp dist/wasm/opt.wasm dist/wasm/op_host_web_bg.wasm
(cd ../.. && bash tools/stage-web-assets.sh packages/op-embedded-canvas/dist/wasm/assets)
node build.mjs dist/wasm dist
(cd dist/qwen && ../../node_modules/.bin/qwapp validate && ../../node_modules/.bin/qwapp build --mode release)
npm test
```

## 宿主边界

- 画布通过 mount_portable 挂载，不启动桌面 daemon，不从宿主页导入账号和密钥。文件由用户选择。Ctrl/Cmd + O 打开，Ctrl/Cmd + S 另存。关闭前请主动另存。
- 千问通过宿主文件选择器打开文件，另存时不会覆盖已有文件。应用工具 canvas.propose 可以提交新稿，用户确认后才会打开。素材按块从应用资源目录读取。界面主题使用 qw.ui.theme，模板和文档配色独立。
- WorkBuddy 可以从插件加载器运行，也可以在解压目录运行 node install.mjs install，使用当前 Node 注册 openpencil-canvas。原 openpencil 服务不动。卸载本次 MCP 条目可运行 node install.mjs remove。桌面客户端可能需要确认信任。只需查看注册 JSON 时运行 node install.mjs config。
- WorkBuddy 独立进程共用当前用户的回环服务，默认空闲 30 分钟退出。缓存的 iframe 只引用静态编辑器。每个 stdio 连接拥有单独的提案路径，UI 文件不会写入会话令牌。不要分享临时链接。已打开的设计默认不会随宿主切换或重新安装自动保存。
- 端侧包的安装与公开市场审核是两条独立流程。千问交互应用为 0.2.1，WorkBuddy 连接器与 Buddy 设计工作台为 0.4.0。原 0.1.1 技能及客户端已有的旧连接器保持原状。

## OpenPencil 设计画布与 Buddy 应用

构建产物 `dist/buddy/OpenPencil 设计画布.html` 可以独立运行，也可作为静态页面部署。三个示例都是 .op 图层，入口可通过 #每周任务看板、#习惯打卡、#产品官网 选择模板。离线版不需要 Node 或 OpenPencil 客户端。

`buddy/application.json` 是首页、场景和工作模式的配置源。腾讯只有在企业建档及创建审核通过后才提供应用 ID 和正式配置。此文件未经过平台导入验证。发布者需在 [Buddy 应用后台](https://open.workbuddy.cn/buddy-app/all) 绑定连接器并验证平台预览。

`open_canvas` 返回按次生成的本机 HTML 产物，供 WorkBuddy 的文件预览面板加载。宿主传递本次工具结果时，卡片和产物会自动配对。旧卡片在右侧产物处于等候状态时点一次「分栏」。只有一个等待中的产物时才能手动配对。共享设计、所在页面、选区与宿主主题，缩放由各自的可见区域决定。编辑冲突需选定保留版本。卡片和实时产物不保存设计，请另存为 .op。不要将本机临时产物用作正式分发的独立 HTML。

本机同时运行多个版本的连接器时，既有会话继续由原来的进程提供服务。升级前请先保存。打包与校验请使用全新的输出目录，避免混入之前的构建。

## WorkBuddy 云端 Agent

0.4.0 新增从画布发起的云端设计请求，与 WorkBuddy 调用本地 MCP 工具的方向相互独立。在线版按精确 Origin 选择同站 OAuth，本机版默认走中国站。授权流程与回调由 op-hub 中的独立 workbuddy 服务提供，服务端申请 user.task.invokable。应用包不携带凭据。

点击 Agent，使用 WorkBuddy 账号完成授权。嵌入版用两分钟内有效的一次性连接码完成本机配对。只有点击生成或请求修改时才发送设计需求。默认不附带图层，选区修改仅附带用户确认的图层 ID、类型、纯文本、字号和纯色填充。最多 24 层。云端任务可能使用账号积分。应用前会检查设计版本和选区，拒绝覆盖已经更新的稿件。生成新稿在当前页新增画板，修改仅能作用于选中的图层。关闭等待窗口不会撤销已创建的云端任务。

静态部署入口为 `/api/v1/workbuddy/canvas`，回调使用同域 `/api/v1/workbuddy/oauth/callback`。发布前请使用正式客户端核对实际授权、任务响应和编辑结果。连接器包仍使用本地插件格式，公开连接器市场需要按平台规范另行配置。

## 独立 Web 编辑器的静态资源

默认构建从同一站点并行读取运行资源，使用完整字体，不依赖外部服务。启用中文预览字体后，画布会先使用预览字形，完整字体在挂载后补载。编辑中的文档、选区与撤销历史会保留。

要构建由 Cloudflare Pages 分发的版本，先按上面的步骤生成 `dist/wasm` 和 `dist/wasm/assets`。在本包目录运行下列命令，将示例域名换成实际的 HTTPS 来源，不带路径或末尾斜线。预览字体需要 FontTools 的 `pyftsubset`，字表包含常用界面和官方模板使用的字符。

```sh
pyftsubset ../../packaging/shared/fonts/NotoSansSC-VF.ttf \
  --unicodes-file=tools/studio-preview-unicodes.txt \
  --output-file=dist/studio-preview.ttf --layout-features='*' \
  --name-IDs='*' --name-languages='*' --notdef-glyph --notdef-outline --recommended-glyphs
OP_STUDIO_PREVIEW_FONT=dist/studio-preview.ttf \
OP_STUDIO_ASSET_ORIGIN=https://assets.example.org \
OP_STUDIO_SITE_ORIGIN=https://editor.example.org \
node build.mjs dist/wasm dist
```

1. 只把 `dist/op-studio-web-assets.zip` 上传到 Pages。构建按清单生成带 SHA-256 文件名的静态资源和 `_headers`，允许编辑器来源跨域读取。不要上传整个 `dist`。公网请求不携带凭据和引荐来源。
2. 将编辑器页面 CSP 的 `connect-src` 加上静态资源来源，保留原有的同源规则。在编辑器站点部署 `dist/studio/`，保留同源文件作为回退。不要给社区 API 或用户文档套用公共缓存策略。
3. 确认浏览器能读取全部资源，阻断 CDN 时能从原站打开，且再次访问可命中本地缓存。旧版页面可能仍持有旧脚本，切换版本时应保留与旧脚本匹配的引擎。

只需要预览字体时，可以仅设置 `OP_STUDIO_PREVIEW_FONT`。不设置 `OP_STUDIO_SITE_ORIGIN` 时，构建不会创建新的 Pages 压缩包。请求路径、长度和摘要来自构建清单，下载和缓存命中时均校验内容。
