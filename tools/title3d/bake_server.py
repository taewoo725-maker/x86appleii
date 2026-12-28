# made in Kim.T.W. 수정일 : 2026-12-25
# 방 3D 굽기용 작은 서버: 이 폴더의 파일을 보여 주고, 페이지가 PUT /out/<이름> 으로 보낸 구운 자료를 결과 폴더에 받아 적는다 (내 PC 안에서만)
import http.server, os, sys, functools
port = int(sys.argv[1]); out = sys.argv[2]; os.makedirs(out, exist_ok=True)
root = os.path.dirname(os.path.abspath(__file__))
class H(http.server.SimpleHTTPRequestHandler):
    def do_PUT(self):
        name = os.path.basename(self.path.split('?')[0])
        if not self.path.startswith('/out/') or not name or name.startswith('.'):
            self.send_error(403); return
        n = int(self.headers.get('Content-Length', '0')); data = self.rfile.read(n)
        with open(os.path.join(out, name), 'wb') as f: f.write(data)
        self.send_response(200); self.send_header('Content-Length', '0'); self.end_headers()
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store'); super().end_headers()
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(('127.0.0.1', port), functools.partial(H, directory=root)).serve_forever()
