# ATK A9 Pro Battery Tray (Rust)

Ứng dụng Windows đọc pin, trạng thái sạc, DPI và polling rate từ đầu thu ATK 8K Nano (VID `373B`, usage page `FF10`). Không dùng Python hay thư viện Rust bên ngoài.

## Sử dụng

- Biên dịch bản release và chuyển `target\release\atk-a9-tray.exe` tới một thư mục cố định. Chạy tệp đó một lần; ứng dụng tự thêm đường dẫn hiện tại vào mục khởi động khi đăng nhập Windows.
- Biểu tượng mới là hình viên pin; phần màu bên trong cho biết mức pin. Tia chớp nghĩa là **đang sạc**; không có tia chớp nghĩa là **không sạc**. Di chuột lên biểu tượng để xem phần trăm, trạng thái sạc và polling rate chính xác. Nếu chuột ngủ, ứng dụng hiển thị trạng thái chưa xác định.
- Nhấp trái để xem pin, trạng thái sạc, DPI và polling rate. Nhấp phải để làm mới, mở ATK Web Hub hoặc thoát.
- Nếu Explorer khởi động lại, ứng dụng tự đăng ký lại biểu tượng.

## Biên dịch

Yêu cầu Rust stable cho `x86_64-pc-windows-gnu`:

```powershell
cargo build --release
```

Tệp tạo ra: `target\release\atk-a9-tray.exe`. Đừng xóa hoặc chuyển tệp sau khi đã chạy, vì mục tự khởi động trỏ tới đường dẫn đó.

Phần giải mã polling rate đã được kiểm chứng bằng gói HID từ thiết bị đặt ở 1.000 Hz (`03` ở byte 5 của phản hồi `82`). Các mức polling khác chưa được thử trực tiếp trên thiết bị này.
