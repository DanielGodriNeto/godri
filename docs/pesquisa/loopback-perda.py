# Reproduz, sem codigo do Godri, pedidos perdidos em 127.0.0.1 na maquina de desenvolvimento.
# Uso: python -I loopback-perda.py  (imprime a contagem de "ok" e de falhas)
import socket, threading, time, collections, concurrent.futures as cf
l=socket.socket(); l.bind(("127.0.0.1",0)); l.listen(512); port=l.getsockname()[1]
res=collections.Counter(); body=b"x"*262144
def serve(c):
    c.settimeout(5); d=b""
    try:
        while b"\r\n\r\n" not in d:
            x=c.recv(4096)
            if not x: res["srv eof before request"]+=1; return
            d+=x
        c.sendall(b"HTTP/1.1 206 X\r\nContent-Length: %d\r\nContent-Range: bytes 0-262143/262144\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"%len(body)+body)
        c.shutdown(1)
        while c.recv(4096): pass
    except OSError as e: res["srv %s after %d"%(type(e).__name__,len(d))]+=1
    finally: c.close()
def acc():
    while True:
        c,_=l.accept(); threading.Thread(target=serve,args=(c,),daemon=True).start()
threading.Thread(target=acc,daemon=True).start()
def get(_):
    t=time.time()
    try:
        s=socket.create_connection(("127.0.0.1",port),10); s.settimeout(10)
        s.sendall(b"GET /file.bin HTTP/1.1\r\nHost: 127.0.0.1:%d\r\nRange: bytes=0-262143\r\nUser-Agent: Godri\r\nConnection: Keep-Alive\r\n\r\n"%port)
        n=0
        while True:
            x=s.recv(65536)
            if not x: break
            n+=len(x)
        s.close(); res["ok" if n>262144 else "short"]+=1
    except OSError as e: res["cli %s %.0fs"%(type(e).__name__,time.time()-t)]+=1
t=time.time()
with cf.ThreadPoolExecutor(32) as p:
    for r in range(150):
        list(p.map(get,range(12)))
        if time.time()-t>100: break
print(dict(res), round(time.time()-t))
