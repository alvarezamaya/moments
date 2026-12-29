/* SPDX-License-Identifier: Apache-2.0 */
#include <math.h>
#include <moments.h>
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    moments_t *state = NULL;
    const double original[] = {1.0, 3.0};
    double incoming[] = {5.0, 7.0, NAN};
    size_t index = SIZE_MAX;
    double mean = 0.0;
    int result = EXIT_FAILURE;

    moments_status_t rc = moments_create(&state);
    if (rc != MOMENTS_OK) goto done;
    rc = moments_push_many(state, original, 2, NULL);
    if (rc != MOMENTS_OK) goto done;

    rc = moments_push_many(state, incoming, 3, &index);
    if (rc != MOMENTS_NON_FINITE || index != 2) goto done;
    printf("Rejected sample %zu (%s)\n", index, moments_status_message(rc));
    rc = moments_mean(state, &mean);
    if (rc != MOMENTS_OK || mean != 2.0) goto done;
    printf("Mean after rejection = %g\n", mean);

    /* The failed call incorporated no prefix. Retry the whole batch. */
    incoming[index] = 9.0;
    rc = moments_push_many(state, incoming, 3, NULL);
    if (rc != MOMENTS_OK) goto done;
    rc = moments_mean(state, &mean);
    if (rc != MOMENTS_OK || mean != 5.0) goto done;
    printf("Mean after retry = %g\n", mean);
    result = EXIT_SUCCESS;

done:
    if (rc != MOMENTS_OK) fprintf(stderr, "%s\n", moments_status_message(rc));
    if (moments_destroy(&state) != MOMENTS_OK) return EXIT_FAILURE;
    return result;
}
