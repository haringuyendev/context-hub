using MediatR;
using Microsoft.AspNetCore.Mvc;

namespace HIS.API.Controllers.IAM
{
    /// <summary>Quản lý người dùng</summary>
    [Route("api/[controller]")]
    [ApiController]
    public class IAMF40030Controller : ControllerBase
    {
        private readonly IMediator _mediator;

        public IAMF40030Controller(IMediator mediator)
        {
            _mediator = mediator;
        }

        [HttpGet("GetUsers")]
        public async Task<IActionResult> GetUsers()
        {
            var result = await _mediator.Send(new IAMF40030Commands.GetUsers());
            return Ok(result);
        }
    }
}
