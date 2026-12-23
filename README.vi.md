# Pennib

Trình soạn thảo native, nhỏ và nhanh cho Windows, làm đúng một việc: mở nhanh một dự án để con người REVIEW những gì AI agent đã làm.

Bản tiếng Anh: [README.md](README.md). Chi tiết (tiếng Anh): [docs/install.md](docs/install.md), [docs/architecture.md](docs/architecture.md), [docs/web-remote.md](docs/web-remote.md).

Phiên bản 0.1.3 (chưa phát hành chính thức). Windows 10/11, x64.

## Vì sao có Pennib

Agent giờ viết phần lớn code. Việc của con người chuyển từ gõ code sang review: mở repo, đọc file, xem diff, giữ phần tốt, bỏ phần xấu. IDE đầy đủ quá nặng cho việc này: nạp extension, lập chỉ mục, chạy language server, mở mất vài giây.

Pennib chỉ phục vụ vòng review:

- Mở thư mục hoặc file gần như tức thì. File được mmap nên file rất lớn mở được mà không phải đọc hết.
- Đọc text có tô màu cú pháp, tìm kiếm, xem thay đổi git.
- Chấp nhận hoặc loại bỏ thay đổi theo file, hunk hoặc từng dòng (stage / unstage / reject).
- Review từ điện thoại qua web view khi không ngồi ở máy: diff có màu cú pháp, stage / commit, giải xung đột merge (giữ ours / theirs / cả hai).
- Một file thực thi native viết bằng Rust + GPUI. Không Electron, không extension host.

Không nằm trong mục tiêu (cố ý không làm):

- Chạy hoặc debug code: không có nút run, debugger, task runner.
- Extension hoặc plugin.
- Language server: không autocomplete, không go-to-definition, không chẩn đoán lỗi, không refactor.
- Thay thế IDE hằng ngày hay VS Code. Có sửa file (gõ, undo, tìm/thay, lưu) nhưng ở mức cơ bản.
- Đa nền tảng. Hiện chỉ Windows (terminal dùng ConPTY, xem HTML dùng WebView2, menu chuột phải là COM của Windows).
- Thao tác git ngoài review: không commit, push, pull, branch, merge UI. Chỉ stage, unstage, reject, discard (cộng với màn hình merge 3 chiều cho file xung đột).

## Pennib so với VS Code

Pennib là công cụ để review, không phải IDE. Viết và debug code bằng VS Code; đọc và duyệt thay đổi của agent bằng Pennib.

| | Pennib | VS Code |
|---|---|---|
| Dung lượng cài | 1 file exe 38 MB | khoảng 1 GB (bản 1.147) |
| Nền tảng chạy | Rust native (GPUI) | Electron, extension host |
| Mở log 187 MB (2 triệu dòng) | hiện cửa sổ khoảng 0,1 đến 0,2 s, 248 MB working set (75 MB riêng), 1 tiến trình | hiện cửa sổ khoảng 1,5 đến 1,8 s, khoảng 2,3 GB trên 9 tiến trình |
| Tô màu cú pháp | tree-sitter, 22 ngôn ngữ | TextMate / semantic, mọi ngôn ngữ theo extension |
| Duyệt thay đổi git (stage / hoàn tác theo hunk hoặc dòng) | có | có |
| Màn hình merge 3 cột | có | có |
| Blame ngay dòng | có (tự làm) | qua extension GitLens |
| Duyệt từ điện thoại (web view, stage / commit) | có, tích hợp sẵn | không (cần tunnel / vscode.dev) |
| Xem trước Markdown / Mermaid / SQLite / CSV / ảnh | tích hợp sẵn | Markdown có sẵn; còn lại qua extension |
| Extension, debugger, task, terminal profile | không | có |
| Language server (gợi ý code, go to definition) | không | có |
| Hệ điều hành | Windows, Linux, macOS (Linux/macOS mới hơn) | Windows, Linux, macOS |

Đo trên một máy Windows 11, VS Code 1.147.0 profile mới không extension, mở cùng một file; Pennib 0.1.0 bản release. Thời gian cửa sổ tính đến lúc cửa sổ chính hiện tên file, bộ nhớ là working set sau 8 giây (của Pennib gồm cả trang file được ánh xạ). Chỉ một máy, 2 đến 3 lần mỗi bên: xem như bậc độ lớn, không phải benchmark phòng lab.

## Tính năng

Xem và sửa
- Xem file lớn bằng mmap với chỉ mục dòng song song; sửa bằng rope buffer có undo/redo và lưu nguyên tử. Phát hiện file đã đổi trên đĩa.
- Tìm / thay trong file (hoa thường, nguyên từ, regex, giữ kiểu chữ), tìm trong thư mục có include/exclude và theo .gitignore, đi tới dòng.
- Tab nằm trên thanh tiêu đề. Thanh tab cuộn ngang khi đầy, không che nút cửa sổ. Ctrl+P (hoặc nút mũi tên cuối thanh tab) mở danh sách tìm kiếm tab đang mở và file trong thư mục dự án.
- Thư mục gần đây: mở Pennib không có tham số sẽ tự động mở lại thư mục đóng gần nhất. File > Open Recent… (Ctrl+R) và sidebar trống liệt kê các thư mục đã mở gần đây (lưu tại `recent-folders.txt` trong thư mục dữ liệu). Trên Windows, danh sách cũng hiện trong Jump List trên Taskbar dưới mục "Recent Folders".
- Nhiều pane: tối đa 3 pane ngang (chia, chuyển focus, gộp).
- Giao diện sáng, tối hoặc theo hệ thống (bảng màu VS Code Dark Modern / Light Modern). Màu cú pháp Dark Modern đang được chỉnh trong đợt hiện tại.
- Thanh trạng thái cho phép đổi thủ công ngôn ngữ của file.

Tô màu cú pháp
- Ngữ pháp tree-sitter cho Rust, JavaScript, TypeScript, TSX, JSON, Python, Go, C, Java, HTML, CSS, Bash, PowerShell, PHP, Ruby, Lua, YAML, TOML, Markdown, Dockerfile, XML, INI. File trên 1 MB dùng bộ lexer nhẹ hơn. SQL, C++, C# dùng lexer có sẵn, trừ khi build với feature `grammar-sql`, `grammar-cpp`, `grammar-csharp` (mỗi cái thêm 5 đến 9,5 MB).

Cây thư mục
- Cây nạp lười (mỗi lần mở chỉ đọc một cấp, không quét đệ quy), icon theo đuôi file và tên thư mục đặc biệt, màu và huy hiệu trạng thái git.
- Menu chuột phải: Open, Open to the Side, Reveal in File Explorer, Select for Compare / Compare with Selected, Copy Path, Copy Relative Path, Rename (F2), Delete (vào Thùng rác), New File, New Folder, Find in Folder, Open in Integrated Terminal.

Review thay đổi git
- Danh sách Changes ở sidebar; diff dạng split hoặc unified cho từng file, xem phần thay đổi (bấm để mở rộng đoạn bị gập) hoặc toàn bộ file. Chuột phải một mục: mở diff hoặc file, Reveal in Files (chuyển sang cây thư mục, mở sẵn các thư mục cha), stage, discard.
- Stage / unstage / reject các dòng đã chọn, stage all / unstage all, discard cả file (có xác nhận).
- Màn hình merge 3 chiều (ours | result | theirs) cho xung đột.
- Blame kiểu GitLens: blame inline ở dòng hiện tại, cột blame tùy chọn, thẻ chi tiết commit khi rê chuột. Chạy ngoài luồng UI, chỉ trong repo bạn đã tin cậy.
- So sánh hai file bất kỳ, trong hoặc ngoài repo.
- Git gọi qua CLI, với cấu hình repo bị vô hiệu hóa (không fsmonitor, external diff, textconv, hook, pager).

Xem trước
- Markdown (vẽ native), gồm khối Mermaid.
- HTML trong WebView2 nhúng (chặn mạng, mặc định tắt script).
- Sơ đồ Mermaid (`.mmd`, `.mermaid`, khối trong md).
- Ảnh (vừa khung, zoom, kéo, nền caro cho vùng trong suốt), SQLite chỉ đọc (bảng, lưới phân trang, schema, truy vấn chỉ đọc), lưới CSV / TSV, cây thu gọn được cho JSON / JSONC / JSONL / YAML / TOML.

Terminal
- Terminal tích hợp (ConPTY, Ctrl+`), chỉ thức khi có output; "Open in Integrated Terminal" từ menu thư mục.
- Nhiều terminal: tab (`+`, Ctrl+Shift+`, Ctrl+Tab để chuyển) và chia pane cạnh nhau trong một tab (`◫`, Ctrl+Shift+5). Bấm vào pane để chọn. Chuột phải sao chép phần đang chọn, không có thì dán (cũng Ctrl+Shift+C / Ctrl+Shift+V, Shift+Insert).

Tích hợp Windows
- Chuột phải: "Open with Pennib" cho file, "Open folder in Pennib" cho thư mục (menu cấp cao nhất của Windows 11, có menu cổ điển dự phòng).
- Tùy chọn thêm vào PATH của người dùng (không cần admin).
- Editor mặc định: `pennib --associate` hoặc Help > Default Editor for Code Files… đăng ký khoảng 120 loại tệp code/văn bản để nhấp đúp mở thẳng bằng Pennib (theo người dùng, không cần admin; `--unassociate` gỡ và trả lại mặc định cũ). Windows giữ quyền quyết định cuối: loại tệp bạn đã chọn app khác, hoặc nhiều app cùng nhận, thì bạn tự chuyển trong Settings > Default apps > Pennib hoặc ở hộp "Select an app" hiện một lần. Script chạy khi nhấp đúp (.py, .js, .ps1, .bat...) và loại tệp của trình duyệt/Excel giữ nguyên; Pennib chỉ có trong Open with.

Web view (cho agent và điện thoại)
- `pennib serve`, `pennib preview`, `pennib changes`: giao diện web bảo vệ bằng token (`--read-only` để chỉ xem). Xem [docs/web-remote.md](docs/web-remote.md).

## Phím tắt

| Phím | Tác dụng |
|---|---|
| Ctrl+S | Lưu |
| Ctrl+W | Đóng tab |
| Ctrl+F / Ctrl+H | Tìm / Thay |
| Ctrl+Shift+F | Tìm trong thư mục |
| F3 / Shift+F3 | Kết quả kế / trước |
| Alt+C / Alt+W / Alt+R / Alt+P (trong ô tìm) | Hoa thường / nguyên từ / regex / giữ kiểu chữ |
| Ctrl+G | Đi tới dòng |
| Ctrl+\ | Chia editor sang phải |
| Ctrl+1, 2, 3 | Focus pane 1, 2, 3 |
| Ctrl+K rồi Ctrl+Trái / Phải | Focus pane trước / sau |
| Ctrl+` | Hiện / ẩn terminal |
| Ctrl+Shift+` / Ctrl+Shift+5 | Tab terminal mới / chia terminal |
| Ctrl+A, C, X, V, Z, Y (Ctrl+Shift+Z) | Chọn hết, copy, cắt, dán, undo, redo |
| F2 / Del (trong cây) | Đổi tên / xóa |
| Alt+F, E, V, G, T, H | Mở menu File, Edit, View, Git, Terminal, Help |
| + / - / 0 / 1 (tab ảnh) | Phóng to / thu nhỏ / vừa khung / 100% |
| Ctrl+P | Nhảy tới tab / file (tìm trong tab đang mở và file dự án) |
| Ctrl+R | Mở thư mục gần đây |

## Bắt đầu nhanh

1. Tải `pennib-<version>-windows-x64.zip` ở trang GitHub Releases (đối chiếu với file `.sha256`), giải nén, hoặc tự build. `pennib.exe` là một file độc lập; xem [docs/install.md](docs/install.md).
2. Chạy, rồi File > Open Folder. Hoặc từ terminal: `pennib C:\duong\dan\du-an`.
3. Tùy chọn: `pennib --install-menu --add-to-path` để có menu chuột phải và lệnh `pennib` trong PATH.

Build từ mã nguồn:

```
cargo build --release --workspace
```

Toolchain được ghim trong `rust-toolchain.toml`. Kết quả: `target\release\pennib.exe`.

## Cập nhật

Khi khởi động (tối đa 12 giờ một lần), Pennib hỏi GitHub Releases xem có bản mới không và hiện "Update X available" ở thanh trạng thái, lần đầu có hộp thoại. Update now tải gói đúng hệ điều hành, kiểm SHA-256 với tệp `.sha256` của bản phát hành, chạy thử bản mới, thay bản đang cài (tệp cũ giữ thành `.old` đến lần mở sau) rồi tự mở lại. Skip this version bỏ qua bản đó; Help > Check for updates kiểm ngay; Help > Check for updates automatically tắt việc kiểm khi mở (hoặc `update_check=0` trong settings.ini, hoặc biến môi trường `PENNIB_NO_UPDATE_CHECK=1`). Không gửi gì ngoài yêu cầu GitHub thông thường.

- Windows: đổi tên exe đang chạy sang bên cạnh rồi chép bản mới vào (cả bản portable lẫn bản đã cài).
- Linux: thay nguyên tử khi thư mục ghi được; nếu không, hiện liên kết bản phát hành thay vì báo lỗi.
- macOS: thay cả `Pennib.app` (hoặc tệp nhị phân trần). Bản build vẫn chưa ký/notarize; tải bằng curl không gắn cờ quarantine.
- Dòng lệnh: `pennib update` báo có bản mới không; `pennib update --yes` cài.
- SHA-256 lấy từ cùng bản phát hành, nên chỉ chống tải hỏng, không chống bản phát hành bị chiếm.

## Linux / macOS

Bản phát hành còn có `pennib-<version>-linux-x64.tar.gz` (`pennib`, `pennib-web`, `pennib.desktop`, `pennib.png`) và cho macOS: `pennib-<version>-macos-arm64-app.zip` / `macos-x64-app.zip` (`Pennib.app`) cùng file `.tar.gz` chứa binary. Đối chiếu từng file với `.sha256`.

- Linux: cần glibc 2.35 trở lên (Ubuntu 22.04, Debian 12 hoặc mới hơn), driver GPU Vulkan hoặc GL và các gói chạy `libxcb1 libxkbcommon0 libxkbcommon-x11-0` (`pennib-web` không cần gói nào trong số đó). Giải nén, chạy `./pennib`. `pennib --associate` ghi `~/.local/share/applications/pennib.desktop` (và icon) rồi đặt Pennib làm editor mặc định qua `xdg-mime`; `pennib uninstall` hoàn tác. Cần git trong PATH (`pennib setup git` in lệnh cài). Để build cần: `build-essential pkg-config clang cmake libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libx11-xcb-dev libwayland-dev libfontconfig-dev libfreetype-dev libssl-dev libzstd-dev` (tên gói Ubuntu/Debian), rồi `cargo build --release -p pennib -p pennib-web`.
- macOS: giải nén `Pennib.app` và kéo vào Applications. Bản build chưa ký, chưa notarize: lần đầu bấm chuột phải > Open, hoặc `xattr -dr com.apple.quarantine Pennib.app`. Cài đặt và dữ liệu nằm ở `~/Library/Application Support/Pennib`. Build từ mã nguồn: `cargo build --release -p pennib -p pennib-web`.
- Phím tắt: trên macOS dùng Cmd thay cho Ctrl ở các bảng trên (Cmd+Q thoát). Terminal vẫn dùng Ctrl thật.
- Không có ngoài Windows: menu chuột phải của Explorer, Add to PATH (tự đặt `pennib` vào PATH), xem trước HTML/Mermaid nhúng trong app (HTML mở bằng trình duyệt; Mermaid hiện ghi chú). Editor mặc định: Linux qua `pennib --associate`; macOS dùng Finder > Get Info > Open with > Change All.
- Xoá file đưa vào thùng rác qua `gio trash` / `trash-put` (Linux) hoặc Finder (macOS); không có công cụ nào thì Pennib từ chối, không xoá vĩnh viễn.
- Bản macOS tác giả chưa chạy thử; chỉ do GitHub Actions build và kiểm thử.

## Quy trình review

1. Chờ agent xong. Mở dự án trong Pennib (chuột phải thư mục, hoặc `pennib .`).
2. Chuyển sidebar sang Changes. Bấm một file để mở diff (Changes / Full file ở trên cùng chuyển giữa phần thay đổi và toàn bộ file).
3. Đọc từng hunk. Chọn dòng rồi Stage selection để chấp nhận, hoặc Reject selection để bỏ. Stage all để chấp nhận tất cả, Discard file để bỏ thay đổi chưa stage của file.
4. Dùng blame để biết dòng nào là lịch sử đã commit, dòng nào chưa commit.
5. Dùng Compare để so hai file bất kỳ.
6. Commit bằng công cụ git quen dùng; Pennib không commit.

Agent hoặc script có thể dùng `pennib changes` và `pennib preview` để lấy link review tương tự trong trình duyệt, kể cả trên điện thoại.

## Dòng lệnh

```
pennib [PATH...]                       mở file/thư mục trong editor
pennib serve [PATH...] [options]       chạy web view (mặc định: thư mục hiện tại, 127.0.0.1)
pennib preview PATH [--line N] [--diff] [--changes] [--json]
pennib changes [DIR] [--json]          link review thay đổi git của DIR
pennib status [--json]                 liệt kê server đang chạy
pennib stop [--port N]                 dừng server (hoặc: pennib serve --stop)
pennib setup git [--winget | --status] lấy git khi máy chưa có (MinGit portable cạnh pennib.exe)
pennib uninstall [--yes]               gỡ menu, PATH và mọi tệp pennib tạo ra; chỉ còn pennib.exe
pennib --version | help
tùy chọn serve: --addr IP  --port N  --lan  --tailscale  --ttl 8h  --idle-timeout D  --background  --json
                --token T  --allow-secrets-files  --trust-git  --log FILE
pennib --install-menu | --uninstall-menu | --purge | --status
pennib --add-to-path | --remove-path | --path-status
pennib --associate | --unassociate [--force] | --assoc-status
```

Mã thoát: 0 ok, 1 lỗi, 2 sai cú pháp. Đầu ra cho máy: thêm `--json`.

### Đoạn dán cho agent

Dán vào AGENTS.md hoặc CLAUDE.md:

```
## Showing the human what to review
Pennib is installed. Do not paste long diffs into chat. Give the human a link instead.
Full recipes: run `pennib help agents` (or `pennib agents`).
- Changed files for review:   pennib changes --json
- A specific file and line:   pennib preview path/to/file --line 42 --json
- A specific file's diff:     pennib preview path/to/file --diff --json
Each command prints one JSON line with a "url" field (it starts a loopback server if none runs).
Show that url to the human. The server expires after 8 hours. Add --read-only when the human only wants to look.
Human on a phone / another device: add --tailscale to the same command (127.0.0.1 links only work on this PC).
Stop it when finished: pennib stop
Never print or log the token part of the url (?t=...) anywhere except to the human who asked.
```

## Giấy phép

MIT, xem [LICENSE](LICENSE). Tài sản của bên thứ ba giữ giấy phép riêng (icon file: `assets/fileicons/THIRD-PARTY-NOTICES.md`; Mermaid: `crates/pennib-web/assets/vendor/LICENSE-mermaid`).

## Hạn chế đã biết

- Mục tiêu chính là Windows 10/11 x64. Có bản Linux (x86_64) và macOS (xem "Linux / macOS"); macOS chưa kiểm tay.
- Chưa có trình cài đặt, chưa ký số; bản phát hành là zip portable kèm checksum SHA256. Xem mục "Packaging gaps" trong [docs/install.md](docs/install.md). Exe chưa ký có thể bị SmartScreen cảnh báo.
- Mục chuột phải cấp cao nhất của Windows 11 cần bật Developer Mode (không cần admin, không cần chứng chỉ). Nếu không, hoặc trên Windows 10, Pennib dùng menu cổ điển (nằm trong "Show more options" ở Windows 11).
- Xem trước HTML và Mermaid trong app cần WebView2 Runtime. Thiếu thì chỉ các preview đó báo không dùng được; phần còn lại vẫn chạy.
- Runtime C được liên kết tĩnh (`.cargo/config.toml`), không cần cài Visual C++ Redistributable.
- Editor cơ bản: không multi-cursor, không code folding, không autocomplete, không LSP, không kiểm tra chính tả.
- Tô màu tree-sitter chỉ cho file tối đa 1 MB; file lớn hơn dùng lexer đơn giản.
- Chế độ ghi (stage, unstage, discard, commit, sửa file văn bản, giải xung đột merge; không bao giờ có terminal) bật mặc định với `pennib serve` trên localhost và `--tailscale` (link `pennib preview` / `pennib changes` chỉ đọc, trừ khi thêm `--allow-edit`); `--read-only` để tắt, `--lan` luôn chỉ đọc. Trình duyệt phải bấm "Enable editing" rồi nhập mã arm mà server in ra (`EDIT ENABLED - arm code: XXXX-XXXX`, cũng nằm trong `arm-code-<port>.txt` ở thư mục dữ liệu của Pennib); mã không bao giờ gửi qua HTTP nên token trong link chỉ đọc được. Với `--tailscale`, thiết bị Tailscale của chính bạn (cùng người dùng theo `tailscale whois`, không gắn tag, không được chia sẻ vào) không cần mã, trong 30 phút không thao tác / tối đa 8 giờ; người khác vẫn cần mã. Khi dùng mã: 15 phút không thao tác, tối đa 60 phút tính từ lần arm đầu tiên, mỗi lúc chỉ một phiên được arm. Mọi thao tác ghi được ghi thành một dòng JSON vào `audit.log` trong thư mục dữ liệu của Pennib. `--lan` là HTTP thường.
- Tính năng git cần git. Máy chưa có: app đề nghị tải Git portable (MinGit chính thức, kiểm SHA-256) vào `pennib-git\` cạnh `pennib.exe`, hoặc Help > Get Git…, hoặc `pennib setup git`; dự phòng là winget (Git for Windows cho cả máy). Blame và thao tác ghi chỉ hoạt động trong repo bạn đã đánh dấu tin cậy trong app.
- Menu chuột phải, PATH và "Delete all data" ghi registry và PATH người dùng; hoàn tác được bằng `--uninstall-menu`, `--remove-path`. `pennib uninstall` (giống "Delete all data", `--purge`) gỡ hết những thứ đó cùng mọi tệp pennib tạo hoặc tải về, chỉ còn `pennib.exe`.
- Kiểm thử chủ yếu tự động kèm ảnh chụp trên một máy (Windows 11 build 26300). Một số hộp thoại và màn hình giao diện sáng chưa được kiểm tay.
