import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from live_nodes import Client, field, value

NODE, NAME = "bevy_ui::ui_node::Node", "bevy_ecs::name::Name"


class LiveNodes(unittest.TestCase):
    def test_values(self):
        self.assertEqual(value("12px"), {"Px": 12.0})
        self.assertEqual(value("-1.5%"), {"Percent": -1.5})
        self.assertEqual(value("auto"), "Auto")
        self.assertEqual(value("Flex"), "Flex")
        self.assertEqual(value("0.5"), 0.5)
        self.assertEqual(value("#ff000000")["Srgba"],
                         {"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 0.0})
        self.assertEqual(value("12px", "Text"), "12px")

    def test_fields(self):
        self.assertEqual(field("width"), ("Node", [".width"]))
        self.assertEqual(field("padding.left"), ("Node", [".padding.left"]))
        self.assertEqual(len(field("padding")[1]), 4)
        self.assertEqual(field("border_color.top"), ("BorderColor", [".top"]))

    def test_set_by_name(self):
        seen = []

        class Host(BaseHTTPRequestHandler):
            def do_POST(self):
                call = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                seen.append(call)
                result = {"world.list_components": {NODE: True, NAME: False},
                          "world.query": [
                              {"entity": 7, "components": {NAME: "dock", NODE: {}}},
                              {"entity": 8, "components": {NAME: "other", NODE: {}}}],
                          }.get(call["method"])
                body = json.dumps({"jsonrpc": "2.0", "id": 1, "result": result}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        with HTTPServer(("127.0.0.1", 0), Host) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            client = Client(server.server_port)
            self.assertEqual(client.pick("dock"), [7])
            client.set(7, "width", "30px")
            server.shutdown()
        self.assertEqual(seen[-1]["params"], {
            "entity": 7, "component": NODE, "path": ".width", "value": {"Px": 30.0}})


if __name__ == "__main__":
    unittest.main()
