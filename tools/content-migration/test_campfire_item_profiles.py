"""Every map campfire must enter the native provider with its burning field."""

import unittest

import campfire_item_profiles as campfires


class CampfireItemProfiles(unittest.TestCase):
    def test_each_campfire_carries_its_own_field_recipe(self):
        document = {"records": []}
        campfires.admit(
            campfires.ROOT,
            document,
            lambda row: row["production_definition"]["production_key"],
        )
        self.assertEqual(
            [
                (
                    row["production_definition"]["production_key"],
                    row["attributes"]["field_condition"]["source"]["server_item_id"],
                    row["attributes"]["field_condition"]["condition"]["element"],
                )
                for row in document["records"]
            ],
            [(f"{campfires.PREFIX}{item}", item, "fire") for item in (1998, 1999, 2000)],
        )


if __name__ == "__main__":
    unittest.main()
