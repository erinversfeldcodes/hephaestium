module Page.Books exposing (Model, Msg(..), init, update, view)

import Html exposing (Html, li, text, ul)
import Http
import Json.Decode as Decode


type Books
    = Loading
    | Failed Http.Error
    | Loaded (List String)


type alias Model =
    { books : Books }


type Msg
    = ReceivedBooks (Result Http.Error (List String))


init : ( Model, Cmd Msg )
init =
    ( { books = Loading }
    , Http.get
        { url = "/api/books"
        , expect = Http.expectJson ReceivedBooks (Decode.list Decode.string)
        }
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        ReceivedBooks (Ok books) ->
            ( { model | books = Loaded books }, Cmd.none )

        ReceivedBooks (Err error) ->
            ( { model | books = Failed error }, Cmd.none )


view : Model -> Html Msg
view model =
    case model.books of
        Loading ->
            text "Loading"

        Failed _ ->
            text "Could not load the books"

        Loaded books ->
            ul [] (List.map (\title -> li [] [ text title ]) books)
