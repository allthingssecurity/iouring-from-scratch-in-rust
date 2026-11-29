/* The kernel's own layout of the ring structures, from the uapi header,
 * printed in the same format as `rawring layout` so diff can compare. */
#include <linux/io_uring.h>
#include <stddef.h>
#include <stdio.h>

#define SZ(t) printf("sizeof " #t " %zu\n", sizeof(struct t))
#define OFF(t, c, f) printf("offsetof " c "." #f " %zu\n", \
                            offsetof(struct t, f))

int main(void)
{
	SZ(io_uring_sqe); SZ(io_uring_cqe); SZ(io_uring_params);
	SZ(io_sqring_offsets); SZ(io_cqring_offsets);
	OFF(io_uring_sqe, "sqe", opcode); OFF(io_uring_sqe, "sqe", flags);
	OFF(io_uring_sqe, "sqe", ioprio); OFF(io_uring_sqe, "sqe", fd);
	OFF(io_uring_sqe, "sqe", off); OFF(io_uring_sqe, "sqe", addr);
	OFF(io_uring_sqe, "sqe", len);
	printf("offsetof sqe.op_flags %zu\n",
	       offsetof(struct io_uring_sqe, rw_flags));
	OFF(io_uring_sqe, "sqe", user_data);
	OFF(io_uring_sqe, "sqe", buf_index);
	OFF(io_uring_sqe, "sqe", personality);
	OFF(io_uring_sqe, "sqe", splice_fd_in);
	OFF(io_uring_sqe, "sqe", addr3);
	OFF(io_uring_cqe, "cqe", user_data); OFF(io_uring_cqe, "cqe", res);
	OFF(io_uring_cqe, "cqe", flags);
	OFF(io_uring_params, "params", sq_entries);
	OFF(io_uring_params, "params", cq_entries);
	OFF(io_uring_params, "params", flags);
	OFF(io_uring_params, "params", features);
	OFF(io_uring_params, "params", wq_fd);
	OFF(io_uring_params, "params", sq_off);
	OFF(io_uring_params, "params", cq_off);
	printf("IORING_OP_READ %d IORING_OP_TIMEOUT %d IORING_OP_ASYNC_CANCEL %d"
	       " IORING_OFF_SQES 0x%llx\n", IORING_OP_READ, IORING_OP_TIMEOUT,
	       IORING_OP_ASYNC_CANCEL, IORING_OFF_SQES);
	return 0;
}
