module Page.Books exposing (Model, Msg(..), init, update, view)

import Html exposing (Html, div, li, text, ul)
import Http
import Json.Decode as Decode


type alias Model =
    { books : Maybe (List String)
    , loading : Bool
    }


type Msg
    = ReceivedBooks (Result Http.Error (List String))


init : ( Model, Cmd Msg )
init =
    ( { books = Nothing, loading = True }
    , Http.get
        { url = "/api/books"
        , expect = Http.expectJson ReceivedBooks (Decode.list Decode.string)
        }
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        ReceivedBooks (Ok books) ->
            ( { model | books = Just books, loading = False }, Cmd.none )

        ReceivedBooks (Err _) ->
            ( { model | loading = False }, Cmd.none )


view : Model -> Html Msg
view model =
    if model.loading then
        text "Loading"

    else
        case model.books of
            Just books ->
                ul [] (List.map (\title -> li [] [ text title ]) books)

            Nothing ->
                div [] []
