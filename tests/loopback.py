"""Run from the crate root with Python and Paramiko. No disk-backed SFTP access."""
import os
import socket
import subprocess
import threading
import time

import paramiko as ssh


class Server(ssh.ServerInterface):
    def check_auth_none(self, username):
        return ssh.AUTH_SUCCESSFUL

    def check_channel_request(self, kind, chanid):
        return ssh.OPEN_SUCCEEDED if kind == "session" else ssh.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED


class Handle(ssh.SFTPHandle):
    def stat(self):
        info = ssh.SFTPAttributes()
        info.st_size = 8
        return info

    def close(self):
        time.sleep(0.05)


class Files(ssh.SFTPServerInterface):
    def open(self, path, flags, attr):
        return Handle()

    def list_folder(self, path):
        result = []
        for name in ["a", "x" * 250, "b"]:
            info = ssh.SFTPAttributes()
            info.filename = name
            result.append(info)
        return result


def serve(listener):
    with listener.accept()[0] as peer, ssh.Transport(peer) as transport:
        transport.add_server_key(ssh.RSAKey.generate(2048))
        transport.set_subsystem_handler("sftp", ssh.SFTPServer, Files)
        transport.start_server(server=Server())
        while transport.is_active():
            time.sleep(0.01)


with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen(1)
    threading.Thread(target=serve, args=(listener,), daemon=True).start()
    subprocess.run(["cargo", "test", "--offline", "--test", "loopback", "--", "--ignored"],
                   env=dict(os.environ, SFTP_FIXTURE_PORT=str(listener.getsockname()[1])),
                   check=True, timeout=120)
