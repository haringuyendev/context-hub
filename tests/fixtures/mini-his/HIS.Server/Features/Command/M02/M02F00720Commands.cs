using MediatR;

namespace HIS.Server.Features.Command.M02
{
    public static class M02F00720Commands
    {
        public record CUPrescription(PrescriptionRequest Request) : IRequest<ResultData<dynamic>>;

        public record GetPrescription(long Id) : IRequest<ResultData<dynamic>>;

        public class CUPrescriptionHandler : IRequestHandler<CUPrescription, ResultData<dynamic>>
        {
            private readonly IM02F00720Service _service;

            public CUPrescriptionHandler(IM02F00720Service service)
            {
                _service = service;
            }

            public async Task<ResultData<dynamic>> Handle(CUPrescription request, CancellationToken ct)
            {
                var id = await _service.Save(request.Request);
                return new ResultData<dynamic>(id);
            }
        }

        public class GetPrescriptionHandler : IRequestHandler<GetPrescription, ResultData<dynamic>>
        {
            private readonly IM02F00720Service _service;

            public GetPrescriptionHandler(IM02F00720Service service)
            {
                _service = service;
            }

            public async Task<ResultData<dynamic>> Handle(GetPrescription request, CancellationToken ct)
            {
                return new ResultData<dynamic>(request.Id);
            }
        }
    }
}
