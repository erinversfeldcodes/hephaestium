FROM python:3.12-slim AS build
WORKDIR /srv
COPY requirements.txt ./
RUN pip install --no-cache-dir --prefix=/install -r requirements.txt

FROM python:3.12-slim
RUN useradd --system --no-create-home app
WORKDIR /srv
COPY --from=build /install /usr/local
COPY app ./app
USER app
CMD ["python", "-m", "app"]
