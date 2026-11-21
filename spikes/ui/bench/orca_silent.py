"""A speech server for Orca that says nothing: Orca still logs every
"SPEECH OUTPUT" line in its debug file, and no sound reaches any speaker."""
from orca import speechserver


class SpeechServer(speechserver.SpeechServer):
    _active_servers = {}
    DEFAULT_SERVER_ID = "silent"

    def __init__(self, server_id="silent"):
        super().__init__(server_id)
        SpeechServer._active_servers[server_id] = self

    @staticmethod
    def get_factory_name():
        return "silent"

    @staticmethod
    def get_speech_servers():
        return [SpeechServer._get_speech_server("silent")]

    def is_responsive(self, timeout=2.0):
        return True

    def get_info(self):
        return ["silent", "silent"]
