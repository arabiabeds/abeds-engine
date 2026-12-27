"""Somebody whom the image calls, for image.sh: the source of the exchange rates, which answers over https only."""
import http.server, ssl

ANSWER = b'{"result": "success", "base_code": "USD", "time_last_update_unix": 1700000000, "rates": {"SAR": 3.76}}'


class Rates(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(ANSWER)))
        self.end_headers()
        self.wfile.write(ANSWER)


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("/made-up/rates.pem", "/made-up/rates.key")
server = http.server.HTTPServer(("", 443), Rates)
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
