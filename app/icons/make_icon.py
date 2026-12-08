import struct, os
# 生成 32x32 ICO：深灰底 + 白色圆环（知默 Orb）
S = 32
px = bytearray()
for y in range(S):
    for x in range(S):
        dx, dy = x - 15.5, y - 15.5
        d = (dx * dx + dy * dy) ** 0.5
        if d < 13.2:
            r = g = b = 0x1F  # 底色
            a = 255
            if 9.5 < d < 11.0:
                r = g = b = 0xE0  # 白色圆环
            elif d < 4.0:
                r = g = b = 0xC0  # 内芯
        else:
            r = g = b = 0
            a = 0
        px += struct.pack('<BBBB', b, g, r, a)  # BGRA
and_mask = b'\x00' * (S * S // 8)
bmp_header = struct.pack('<IiiHHIIiiII', 40, S, S * 2, 1, 32, 0, len(px) + len(and_mask), 0, 0, 0, 0)
img = bmp_header + bytes(px) + and_mask
ico = struct.pack('<HHH', 0, 1, 1) + struct.pack('<BBBBHHII', S, S, 0, 0, 1, 32, len(img), 22) + img
out = os.path.join(os.path.dirname(__file__), 'icon.ico')
open(out, 'wb').write(ico)
print('icon written', os.path.getsize(out), 'bytes')