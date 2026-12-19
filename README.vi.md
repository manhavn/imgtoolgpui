# ImgTool GPUI — bản chuyển đổi từ eframe/egui

Đây là mã nguồn **đang chuyển đổi** từ ImgTool cũ sang giao diện desktop bằng **GPUI**. Các module xử lý ảnh, annotation, undo/redo, đọc/ghi ảnh và clipboard được tận dụng lại. `eframe`, `egui` và `epaint_default_fonts` đã được gỡ khỏi Cargo dependencies.

## Danh tính mới (tạm chọn)

- **Tên project / Cargo package:** `imgtoolgpui`
- **Tên lệnh CLI / executable:** `imgtoolgpui`
- **Tên cửa sổ:** `ImgTool GPUI`
- **GitHub remote đề xuất:** `https://github.com/manhavn/imgtoolgpui.git`

> Lưu ý: repo GitHub này **chưa được tạo**, và mã nguồn này **chưa được push**. Có thể thay lại toàn bộ tên khi bạn quyết định tên chính thức.

## Chạy trên máy có Rust

Cài Rust stable, và các thư viện đồ họa hệ thống theo hướng dẫn [GPUI](https://gpui.rs/docs/installation/). Sau đó chạy tại thư mục project:

```bash
cargo check
cargo test
cargo run --release -- ~/Pictures/anh.png
cargo build --release
```

Sau khi build:

```bash
./target/release/imgtoolgpui --help
./target/release/imgtoolgpui --install-desktop
./target/release/imgtoolgpui --print-stable-path
```

Tạo repository **mới** trên tài khoản GitHub trước, sau đó:

```bash
git init
git add .
git commit -m "Migrate GUI from egui to GPUI"
git branch -M main
git remote add origin https://github.com/manhavn/imgtoolgpui.git
git push -u origin main
```

Nếu muốn đổi tên CLI / Git mới, cập nhật `Cargo.toml`, `src/desktop.rs`, `src/main.rs`, `build-release.sh`, `README.md` rồi build lại.

## Bản phát hành Linux

Các gói `.tar.gz` Linux do `build-release.sh` / `build-all.sh` tạo ra đóng gói
sẵn các thư viện GUI không thuộc hệ thống (`libxkbcommon`, `libxkbcommon-x11`,
`libxcb`, `libxcb-xkb`, `libXau`, `libXdmcp`) trong thư mục `lib/` cạnh binary,
kèm `DT_RPATH=$ORIGIN/lib`. Giải nén toàn bộ archive rồi chạy `./imgtoolgpui`;
không cần cài trước `libxkbcommon-x11-0` hay các gói runtime X11/XKB khác. Driver
GPU, display server (kể cả thư viện Wayland client) và desktop portal vẫn lấy từ
hệ thống.

## Các giới hạn hiện tại

- Chưa kiểm thử build/thực thi trên môi trường bàn giao vì máy này không cài `cargo`/`rustc`.
- Một số thao tác tương tác nâng cao của giao diện egui cũ chưa đạt mức tương đương; đặc biệt chưa có ô nhập văn bản GPUI hỗ trợ bộ gõ tiếng Việt (IME) đầy đủ, tay nắm resize annotation và drag-and-drop file.
- Khi kéo bút, preview hiện được rasterize lại ở độ phân giải gốc; ảnh lớn có thể chậm. Đây là bản port nền tảng, chưa phải bản tối ưu hiệu năng/production.
- Cơ chế lưu ảnh vẫn render ở độ phân giải gốc của ảnh; **Save nhanh tạo file PNG mới**, không ghi đè file gốc.
