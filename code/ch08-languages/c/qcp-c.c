/* Copy SRC to DST with QD blocks in flight, in C with liburing.
 * Usage: qcp-c SRC DST [BLOCK_KIB] [QD] */
#include <errno.h>
#include <fcntl.h>
#include <liburing.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

struct slot { char *buf; off_t off; size_t len, have, sent; };
static off_t next, size;
static size_t bs;

static int take(struct slot *s)
{
	if (next >= size)
		return 0;
	s->off = next;
	s->len = size - next < (off_t)bs ? (size_t)(size - next) : bs;
	s->have = s->sent = 0;
	next += s->len;
	return 1;
}

static void queue(struct io_uring *r, struct slot *s, int i, int src, int dst)
{
	struct io_uring_sqe *e = io_uring_get_sqe(r);

	if (s->have < s->len)
		io_uring_prep_read(e, src, s->buf + s->have, s->len - s->have,
				   s->off + s->have);
	else
		io_uring_prep_write(e, dst, s->buf + s->sent, s->len - s->sent,
				    s->off + s->sent);
	io_uring_sqe_set_data64(e, i);
}

int main(int argc, char **argv)
{
	struct io_uring ring;
	struct io_uring_cqe *c;
	struct stat st;
	int qd, busy = 0, src, dst, ret;

	if (argc < 3) {
		fprintf(stderr, "usage: qcp-c SRC DST [BLOCK_KIB] [QD]\n");
		return 2;
	}
	bs = (argc > 3 ? atoi(argv[3]) : 128) * 1024;
	qd = argc > 4 ? atoi(argv[4]) : 8;
	src = open(argv[1], O_RDONLY);
	dst = open(argv[2], O_WRONLY | O_CREAT | O_TRUNC, 0644);
	if (src < 0 || dst < 0 || fstat(src, &st) < 0) {
		perror("open");
		return 1;
	}
	size = st.st_size;
	struct slot *slots = calloc(qd, sizeof(*slots));
	ret = io_uring_queue_init(qd, &ring, 0);
	if (ret < 0) {
		fprintf(stderr, "io_uring_queue_init: %s\n", strerror(-ret));
		return 1;
	}
	for (int i = 0; i < qd; i++) {
		slots[i].buf = malloc(bs);
		if (take(&slots[i])) {
			queue(&ring, &slots[i], i, src, dst);
			busy++;
		}
	}
	while (busy > 0) {
		io_uring_submit_and_wait(&ring, 1);
		unsigned head, seen = 0;
		io_uring_for_each_cqe(&ring, head, c) {
			struct slot *s = &slots[c->user_data];

			seen++;
			if (c->res <= 0) {
				fprintf(stderr, "qcp-c: %s\n",
					strerror(c->res ? -c->res : EIO));
				return 1;
			}
			if (s->have < s->len)
				s->have += c->res;
			else
				s->sent += c->res;
			if (s->sent < s->len || take(s))
				queue(&ring, s, c->user_data, src, dst);
			else
				busy--;
		}
		io_uring_cq_advance(&ring, seen);
	}
	return 0;
}
