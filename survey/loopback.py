import fcntl
import socket
import struct

fcntl.ioctl(socket.socket(), 0x8914, struct.pack('16sH14x', b'lo', 0x41))  # SIOCSIFFLAGS, IFF_UP | IFF_RUNNING
