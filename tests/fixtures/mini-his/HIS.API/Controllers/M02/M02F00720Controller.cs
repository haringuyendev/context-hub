using MediatR;
using Microsoft.AspNetCore.Mvc;

namespace HIS.API.Controllers.M02
{
    /// <summary>Chỉ định thuốc</summary>
    [Route("api/[controller]")]
    [ApiController]
    public class M02F00720Controller : ControllerBase
    {
        private readonly IMediator _mediator;

        public M02F00720Controller(IMediator mediator)
        {
            _mediator = mediator;
        }

        [HttpPost("CUPrescription")]
        public async Task<IActionResult> CUPrescription([FromBody] PrescriptionRequest request)
        {
            var result = await _mediator.Send(new M02F00720Commands.CUPrescription(request));
            return Ok(result);
        }

        [HttpGet("GetPrescription")]
        public async Task<IActionResult> GetPrescription([FromQuery] long id)
        {
            var result = await _mediator.Send(new M02F00720Commands.GetPrescription(id));
            return Ok(result);
        }
    }
}
