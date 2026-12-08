module Page.BooksTest exposing (suite)

import Expect
import Http
import Page.Books as Books
import Test exposing (Test, describe, test)
import Test.Html.Query as Query
import Test.Html.Selector exposing (text)


suite : Test
suite =
    describe "Page.Books"
        [ test "shows Loading before the request returns" <|
            \_ ->
                Books.init
                    |> Tuple.first
                    |> Books.view
                    |> Query.fromHtml
                    |> Query.has [ text "Loading" ]
        , test "shows the error text when the request failed" <|
            \_ ->
                Books.init
                    |> Tuple.first
                    |> (\model -> Books.update (Books.ReceivedBooks (Err Http.NetworkError)) model)
                    |> Tuple.first
                    |> Books.view
                    |> Query.fromHtml
                    |> Query.has [ text "Could not load the books" ]
        , test "shows each title when loaded" <|
            \_ ->
                Books.init
                    |> Tuple.first
                    |> (\model -> Books.update (Books.ReceivedBooks (Ok [ "Dune" ])) model)
                    |> Tuple.first
                    |> Books.view
                    |> Query.fromHtml
                    |> Query.has [ text "Dune" ]
        ]
