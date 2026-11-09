# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
import socket, time, sys
s=socket.socket(socket.AF_UNIX); s.settimeout(3); s.connect('/tmp/qm.sock'); s.settimeout(0.3)
def cmd(c,w=0.2):
    s.sendall((c+'\n').encode()); time.sleep(w)
    try: s.recv(65536)
    except Exception: pass
for a in sys.argv[1:]:
    if a.startswith('sleep:'): time.sleep(float(a[6:]))
    elif a.startswith('shot:'): cmd('screendump '+a[5:], 1.0)
    elif a.startswith('mm:'): dx,dy=a[3:].split(','); cmd('mouse_move %s %s'%(dx,dy), 0.3)   # 2.4 마우스 움직임
    elif a.startswith('mb:'): cmd('mouse_button '+a[3:], 0.3)                                  # 2.4 단추 (1 왼쪽, 2 오른쪽, 0 뗌)
    else: cmd('sendkey '+a, 0.25)
